import { OWN_SPECS, fieldsOf, ownName, ownSpec, withSetting, type StudySettings } from "./studySettings";
import { OWN_STUDIES, useDrawnStudies, useStudyEngine, type StudyInfo } from "./studies";
import { ChartBoxFrame, PaneHandle } from "./ChartBoxFrame";
import {
  ChartLegend, OrderKinds, ScriptFinder, ScriptSettings, ShowList,
  type LegendRow, type Placing, type ScriptRun,
} from "./ChartControls";
import { type ChartOrders, DraftLines, OneClickCard, OrderCard, TradeBar, WaitingCard } from "./OrderOnChart";
import { addLine, brokerLots, draftProblem, entryOf, kindAt, moveLine, newDraft, orderCommand, type OrderDraft, type Side, type TradeBarPlace } from "./chartOrder";
import { type ChartBox, firstBox, VOLUME_BOX } from "./chartBox";
import { drawPaneBack, drawPaneFigure, drawPaneStudy, drawPriceStudy, type PaneRect, panes, type StudyPlot } from "./studyDrawing";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link } from "../app/router";
import { TIMEFRAMES, type Timeframe } from "./bars";
import {
  computeATR,
  computeBollinger,
  computeEMA,
  computeHeikinAshi,
  computeMACD,
  computeRangeBars,
  computeRenko,
  computeRiskReward,
  computeRSI,
  computeSessionLevels,
  computeSMA,
  computeSuperTrend,
  computeVWAP,
  formatScaleLabel,
  priceToY,
  yToPrice,
  type CandleBar,
  type ChartDrawing,
  type ChartStyle,
  type DrawingTool,
  type ScaleMode,
} from "./chart-math";
import { LineBatch, QuadBatch, WebGL2QuadRenderer } from "./gpuRenderer";
import { effectiveMagnetMode, nextMagnetMode, snapToBarOhlc, type MagnetMode, type OhlcField } from "./magnet";
import { isFormulaExpression } from "./formula";
import { marketName } from "../signals/describe";
import { PALETTE_LABEL, usePalette, type PaletteChoice } from "../app/palette";
import { chartColours, withAlpha } from "./chartColours";
import { compareLine } from "./compare";
import { drawingAt, drawingPixels, drawTool, hitDrawing, moveDrawing, type DrawingGeometry } from "./drawingTools";
import {
  DEFAULT_ATM_TEMPLATES,
  type AtmTemplate,
} from "./atm";
import { buildTpoProfile } from "./orderflow-calc";
import { barCountdown, indexOfTime, niceTimeStep, openAt, timeAxisTicks, timeOfIndex } from "./timeAxis";
import { AXIS_LINE_HEIGHT, fallbackDigits, formatPrice, priceAxis } from "./priceAxis";
import { formatLots, levelTagText, moneyAtLevel, pendingTagText, positionTagText, stackTags, targetLabels } from "./tradeTags";
import {
  summarizeViewIndicators,
  type SavedChartView,
  type SavedPineChartScript,
  type SavedViewOverlays,
} from "./workspace";
import { DEFAULT_LIVE, marketKey, readDrawings, readLive, same, SHOW_ALL, writeDrawings, writeLive, type Extra, type LiveChart, type Shown } from "./liveChart";
import { keepWarnings, rangeBoxes, useSizeReady, type PriceRanges } from "./priceRange";
import { ScriptTables } from "./ScriptTables";
import type { PineTable } from "./pineTable";
import "./chart-terminal.css";

export interface LiveChartTrade {
  ticket: number;
  isPending: boolean;
  side: "buy" | "sell";
  volume: number;
  entry: number;
  sl: number;
  tp: number;
  pnl: number;
  /** The broker's order kind for a pending order, e.g. "buy_limit". */
  kind?: string | undefined;
  /** The broker's tick size and tick value for this market; without both, levels show no money. */
  tickSize?: number | undefined;
  tickValue?: number | undefined;
}

export interface InstalledScript {
  id: string;
  title: string;
  values: Record<string, unknown>;
}

export interface PineVisualOverlay {
  /** The script that drew it. */
  id?: string | undefined;
  title: string;
  overlay: boolean;
  plots?: { title: string; color?: string | null; width?: number; style?: string; overlay?: boolean; points: [number, number][] }[] | undefined;
  shapes?: { time: number; price: number; shape: string; location: string; color?: string | null; text?: string }[] | undefined;
  hlines?: { price: number; title?: string; color?: string | null }[] | undefined;
  bgcolors?: { time: number; color: string }[] | undefined;
  barcolors?: { time: number; color: string }[] | undefined;
  lines?: { t1: number; p1: number; t2: number; p2: number; color?: string | null; width?: number }[] | undefined;
  boxes?: { t1: number; top: number; t2: number; bottom: number; border_color?: string | null; bg_color?: string | null; text?: string }[] | undefined;
  labels?: { time: number; price: number; text: string; color?: string | null }[] | undefined;
  tables?: PineTable[] | undefined;
}

export interface UnifiedChartProps {
  bars: CandleBar[];
  symbol: string;
  timeframe: Timeframe;
  dark: boolean;
  /**
   * The broker's digits for this symbol (its spec). Every caller that has the
   * spec passes it; without it the chart reads the decimals off the feed's own
   * prices (fallbackDigits in priceAxis.ts).
   */
  digits?: number | undefined;
  symbols?: string[];
  /** Price history of another market, for laying it over this one. */
  loadCompare?: ((symbol: string, timeframe: Timeframe) => Promise<CandleBar[]>) | undefined;
  onSymbolChange?: (symbol: string) => void;
  onTimeframeChange?: (tf: Timeframe) => void;
  pineOverlays?: PineVisualOverlay[];
  /** The member's own scripts that are on the chart. */
  pineScripts?: SavedPineChartScript[];
  /** Installed from the marketplace. The hub runs them, so their code never comes here. */
  installedScripts?: InstalledScript[];
  /** What the last run of each script said, by its id. */
  scriptRuns?: Record<string, ScriptRun>;
  /** New settings for a script, own or installed. */
  onScriptInputs?: ((id: string, values: Record<string, unknown>) => void) | undefined;
  /** My scripts and the marketplace. Left out where scripts cannot be added. */
  scripts?: Omit<Parameters<typeof ScriptFinder>[0], "query"> | undefined;
  /** Opens the script editor or the marketplace in `pinePanel`. */
  onOpenScripts?: ((tab: "editor" | "marketplace") => void) | undefined;
  /** Opens that tab at once: a link from the menu asked for it. */
  openScripts?: { tab: "editor" | "marketplace" } | null | undefined;
  /** How many charts, and what else the page adds to the Layout sheet. */
  layoutPanel?: ReactNode;
  /** One of several charts: its legend starts closed and it has no switches of its own. */
  secondary?: boolean;
  /** The member's price alerts on this market. */
  alertLines?: { id: string; price: number; paused: boolean }[] | undefined;
  onMoveAlert?: ((id: string, price: number) => void) | undefined;
  onTogglePineScript?: (id: string) => void;
  onEditPineScript?: (script: SavedPineChartScript) => void;
  onRemovePineScript?: (id: string) => void;
  onApplyPineScripts?: (scripts: SavedPineChartScript[]) => void;
  pinePanel?: ReactNode;
  orderflowPanel?: ReactNode;
  tradeHref?: string;
  liveLabel?: string | undefined;
  loading?: boolean;
  /** Why there is nothing to draw, and how to ask again. */
  empty?: { words: string; retry: () => void } | null;
  savedViews?: SavedChartView[];
  /** The chart settings and drawings every app shares; null until they are known. */
  shared?: Extra | null;
  /** The user changed the shared settings or drawings: apply it to the newest saved ones. */
  onShared?: ((change: (latest: Extra) => Extra) => void) | undefined;
  activeViewId?: string | null;
  viewsSyncing?: boolean;
  onSaveView?: (view: SavedChartView, mode: "create" | "update") => void;
  onDeleteView?: (id: string) => void;
  onActivateView?: (id: string | null) => void;
  liveQuote?: { bid: number; ask: number } | null | undefined;
  liveTrades?: LiveChartTrade[] | undefined;
  atmTemplates?: AtmTemplate[] | undefined;
  activeAtmId?: string | undefined;
  onSelectAtm?: ((id: string) => void) | undefined;
  onModifyTradeLine?: ((ticket: number, role: "sl" | "tp", newPrice: number) => Promise<void>) | undefined;
  /** Closes a position or cancels a pending order, after the owner confirms on the chart. */
  onCloseTrade?: ((ticket: number) => Promise<void>) | undefined;
  /** The account currency, for money on the trade tags. */
  accountCurrency?: string | undefined;
  /** Merged trades on this market, under the quick buttons. */
  tradePanel?: ReactNode;
  onBatchAction?: ((action: "be_winners" | "close_winners" | "flatten_symbol") => Promise<void>) | undefined;
  tradeNotice?: string | undefined;
  /** Where price is likely to end up, from the account's own broker. */
  likely?: PriceRanges | undefined;
  onPlaceFromBox?: ((side: "buy" | "sell", entry: number, sl: number, tp: number) => void) | undefined;
  /** Right-axis `+` or selected-drawing alert trigger: creates a live hub-backed price alert. */
  onCreateAlertAtPrice?: ((price: number) => void) | undefined;
  /** Placing orders from the chart. Left out when no account is connected. */
  orders?: ChartOrders | undefined;
  /** Synchronized crosshair timestamp (UTC seconds) driven by sibling panes / pop-out windows. */
  syncedTimeSec?: number | null | undefined;
  /** Emitted whenever this chart's crosshair moves over a bar timestamp (or leaves). */
  onCrosshairTimeChange?: ((timeSec: number | null) => void) | undefined;
  /** Synchronized bar-replay cutoff timestamp (UTC seconds) driven by the primary chart. */
  replayCutoffTime?: number | null | undefined;
  /** Emitted by the primary chart whenever bar-replay active cutoff changes. */
  onReplayTimeChange?: ((cutoffSec: number | null) => void) | undefined;
}

const FITTED = ["upper", "lower", "middle", "trend", "cloud_a", "cloud_b"];

const ONE_CLICK_KEY = "uc.one_click_account";
function readOneClick(): string {
  try {
    return window.localStorage.getItem(ONE_CLICK_KEY) ?? "";
  } catch {
    return "";
  }
}

type OscillatorPane = "none" | "rsi" | "macd" | "atr";
type VolumeDock = "right" | "left" | "bottom" | "off";
type DrawerKind = "none" | "markets" | "views" | "indicators" | "style" | "pine" | "orderflow" | "order" | "script" | "study";
const DRAWER_WORDS: Record<DrawerKind, string> = {
  none: "", markets: "Markets", views: "Saved views", indicators: "Scripts and studies", style: "Chart layout",
  pine: "Pine script", orderflow: "Order flow", order: "Place an order on the chart", script: "Script settings", study: "Study settings",
};

type OverlayFlags = SavedViewOverlays;

const STYLES: { id: ChartStyle; label: string }[] = [
  { id: "candles", label: "Candles" },
  { id: "hollow", label: "Hollow" },
  { id: "heikin_ashi", label: "Heikin Ashi" },
  { id: "bars", label: "OHLC" },
  { id: "line", label: "Line" },
  { id: "area", label: "Area" },
  { id: "renko", label: "Renko" },
  { id: "range", label: "Range" },
  { id: "tpo", label: "TPO Profile" },
];

const SHORT_TF: Record<Timeframe, string> = {
  M1: "1m",
  M5: "5m",
  M15: "15m",
  M30: "30m",
  H1: "1H",
  H4: "4H",
  D1: "1D",
};

const TOOLS: { id: DrawingTool; label: string; short: string; pts: number }[] = [
  { id: "move", label: "Pan", short: "Pan", pts: 0 },
  { id: "trend_line", label: "Trend line", short: "Trend", pts: 2 },
  { id: "hline", label: "Horizontal line", short: "H-Line", pts: 1 },
  { id: "ray", label: "Ray", short: "Ray", pts: 2 },
  { id: "hray", label: "Horizontal ray", short: "H-Ray", pts: 1 },
  { id: "vline", label: "Vertical line", short: "V-Line", pts: 1 },
  { id: "channel", label: "Parallel channel", short: "Channel", pts: 3 },
  { id: "arrow", label: "Arrow", short: "Arrow", pts: 2 },
  { id: "path", label: "Path", short: "Path", pts: Infinity },
  { id: "rect", label: "Zone box", short: "Box", pts: 2 },
  { id: "fib", label: "Fibonacci", short: "Fib", pts: 2 },
  { id: "fib_ext", label: "Fibonacci extension", short: "Fib ext", pts: 3 },
  { id: "ellipse", label: "Ellipse", short: "Ellipse", pts: 2 },
  { id: "anchored_vwap", label: "Anchored VWAP", short: "A-VWAP", pts: 1 },
  { id: "frvp", label: "Volume profile of a range", short: "Profile", pts: 2 },
  { id: "price_range", label: "Price range", short: "Range", pts: 2 },
  { id: "text", label: "Text", short: "Text", pts: 1 },
  { id: "long_position", label: "Long R:R", short: "Long", pts: 3 },
  { id: "short_position", label: "Short R:R", short: "Short", pts: 3 },
  { id: "measure", label: "Measure", short: "Rule", pts: 2 },
];

const FIB_LEVELS = [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1];

/** Size of the price-axis text, in CSS px; its line height sets the label density. */
const AXIS_FONT_PX = 10.5;

/**
 * Digits for a chart that was given none: read off the completed candles the
 * feed sent. The forming candle is left out because its close is a mid price
 * worked out here, with one decimal more than the feed has.
 */
function digitsFromBars(bars: readonly CandleBar[]): number {
  const done = bars.length > 1 ? bars.slice(Math.max(0, bars.length - 61), -1) : bars;
  return fallbackDigits(done.flatMap((b) => [b.open, b.high, b.low, b.close]));
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/**
 * A time-axis label the way the Android chart writes it: the clock time, and
 * the date ("24 Sep") on daily candles and where a day starts.
 */
function fmtTimeLabel(epochSec: number, tf: string): string {
  const dt = new Date(epochSec * 1000);
  const hh = String(dt.getUTCHours()).padStart(2, "0");
  const mm = String(dt.getUTCMinutes()).padStart(2, "0");
  if (tf === "D1" || (hh === "00" && mm === "00")) {
    return `${String(dt.getUTCDate()).padStart(2, "0")} ${MONTHS[dt.getUTCMonth()]}`;
  }
  return `${hh}:${mm}`;
}

const NO_SCRIPTS: InstalledScript[] = [];
const NO_PINE: PineVisualOverlay[] = [];
const NO_TRADES: LiveChartTrade[] = [];
const NO_DRAWINGS: ChartDrawing[] = [];
const NO_ALERTS: { id: string; price: number; paused: boolean }[] = [];
const OVERLAY_WORDS: Record<keyof SavedViewOverlays, [string, string]> = {
  ema20: ["EMA 20", "ema20"], ema50: ["EMA 50", "ema50"], ema200: ["EMA 200", "ema200"], sma20: ["SMA 20", "sma20"],
  bollinger: ["Bollinger", "bb"], vwap: ["VWAP", "vwap"], supertrend: ["SuperTrend", "st"], levels: ["Day levels", "lvl"],
};
const VOLUME_WORDS = { right: "Volume profile, right", left: "Volume profile, left", bottom: "Volume" } as const;

export function UnifiedChart({
  bars,
  symbol,
  timeframe,
  dark,
  digits,
  loadCompare,
  symbols = [symbol],
  onSymbolChange,
  onTimeframeChange,
  pineOverlays: allPineOverlays = NO_PINE,
  pineScripts = [],
  installedScripts = NO_SCRIPTS,
  scriptRuns = {},
  onScriptInputs,
  scripts,
  onOpenScripts,
  openScripts,
  layoutPanel,
  secondary = false,
  alertLines = NO_ALERTS,
  onMoveAlert,
  onTogglePineScript,
  onEditPineScript,
  onRemovePineScript,
  onApplyPineScripts,
  pinePanel,
  orderflowPanel,
  tradeHref = "/trade",
  liveLabel,
  loading = false,
  empty = null,
  savedViews = [],
  activeViewId = null,
  viewsSyncing = false,
  shared = null,
  onShared,
  onSaveView,
  onDeleteView,
  onActivateView,
  liveQuote = null,
  liveTrades = [],
  atmTemplates = DEFAULT_ATM_TEMPLATES,
  activeAtmId,
  onSelectAtm,
  onModifyTradeLine,
  tradePanel,
  onBatchAction,
  tradeNotice = "",
  likely,
  onPlaceFromBox,
  onCreateAlertAtPrice,
  orders,
  syncedTimeSec = null,
  onCrosshairTimeChange,
  replayCutoffTime = null,
  onReplayTimeChange,
  onCloseTrade,
  accountCurrency,
}: UnifiedChartProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const gpuCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const gpuRendererRef = useRef<WebGL2QuadRenderer | null>(null);
  const gpuBatchRef = useRef<QuadBatch>(new QuadBatch(4096));
  const gpuLineBatchRef = useRef<LineBatch>(new LineBatch(4096));
  const [gpuActive, setGpuActive] = useState(false);
  const [magnetMode, setMagnetMode] = useState<MagnetMode>("off");
  const [magnetSnap, setMagnetSnap] = useState<{ x: number; y: number; field: OhlcField; price: number } | null>(null);
  const [axisMenu, setAxisMenu] = useState<{ price: number; y: number } | null>(null);
  // Colours come from the design tokens, for this theme and the member's palette.
  const [palette, setPalette] = usePalette();
  const colours = useMemo(() => chartColours(dark, palette), [dark, palette]);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const [size, setSize] = useState({ width: 860, height: 520 });
  const [style, setStyle] = useState<ChartStyle>("candles");
  const [scaleMode, setScaleMode] = useState<ScaleMode>("linear");
  const [tool, setTool] = useState<DrawingTool>("move");
  const [drawings, setDrawings] = useState<ChartDrawing[]>([]);
  const [undoStack, setUndoStack] = useState<ChartDrawing[][]>([]);
  const [redoStack, setRedoStack] = useState<ChartDrawing[][]>([]);
  const [pendingPts, setPendingPts] = useState<{ time: number; price: number }[]>([]);
  const [crosshair, setCrosshair] = useState<{ x: number; y: number } | null>(null);
  const [hoverZone, setHoverZone] = useState<"plot" | "y-axis" | "x-axis">("plot");

  // Slide-up drawers & collapsible drawing rail
  const [drawer, setDrawer] = useState<DrawerKind>("none");
  useEffect(() => {
    if (!openScripts) return;
    onOpenScripts?.(openScripts.tab);
    setDrawer("pine");
  }, [openScripts]);
  const [drawRailOpen, setDrawRailOpen] = useState(false);
  const [wide] = useState(() => typeof window !== "undefined" && window.innerWidth >= 900);
  const [fullscreen, setFullscreen] = useState(false);
  const [marketFilter, setMarketFilter] = useState("");
  const [viewNameDraft, setViewNameDraft] = useState("");
  const [viewFilter, setViewFilter] = useState("");
  const [dragTradePreview, setDragTradePreview] = useState<{
    ticket: number;
    role: "sl" | "tp";
    price: number;
  } | null>(null);
  const [pendingTradeEdit, setPendingTradeEdit] = useState<{
    ticket: number;
    role: "sl" | "tp";
    price: number;
  } | null>(null);
  const [tradeBusy, setTradeBusy] = useState(false);

  // Native-app indicator parity
  const [overlays, setOverlays] = useState<OverlayFlags>({
    ema20: true,
    ema50: false,
    ema200: false,
    sma20: false,
    bollinger: false,
    vwap: false,
    supertrend: false,
    levels: true,
  });
  const [oscPane, setOscPane] = useState<OscillatorPane>("none");
  const [volumeDock, setVolumeDock] = useState<VolumeDock>("right");
  const [volumeBox, setVolumeBox] = useState<ChartBox | null>(null);
  const [studyBoxes, setStudyBoxes] = useState<Record<string, ChartBox>>({});
  const [tradeBar, setTradeBar] = useState<TradeBarPlace | null>(null);
  const [heldDraft, setDraft] = useState<OrderDraft | null>(null);
  // An order belongs to the market it was drawn on.
  const draft = heldDraft?.symbol === symbol ? heldDraft : null;
  const draggingOrder = useRef(false);
  // Kept on this device and tied to one account, so switching accounts turns it off.
  const [oneClickFor, setOneClickFor] = useState(() => readOneClick());
  const [askOneClick, setAskOneClick] = useState(false);
  const [dragAlert, setDragAlert] = useState<{ id: string; price: number } | null>(null);
  const [chosenLots, setChosenLots] = useState<{ symbol: string; lots: number } | null>(null);
  /** The placed study showing its handles: "volume" or a study's key. */
  const [boxSelected, setBoxSelected] = useState<string | null>(null);
  const [studies, setStudies] = useState<string[]>([]);
  /** What a study is set to, where that is not its usual setting. */
  const [settings, setSettings] = useState<StudySettings>({});
  const [studyFilter, setStudyFilter] = useState("");
  const [hidden, setHidden] = useState<string[]>([]);
  const [show, setShow] = useState<Record<Shown, boolean>>(SHOW_ALL);
  useEffect(() => keepWarnings(show), [show]);
  const [legendOpen, setLegendOpen] = useState<boolean | null>(null);
  /** The script whose settings are open. */
  const [settingsFor, setSettingsFor] = useState("");
  const [settingRefused, setSettingRefused] = useState("");
  const [heldPlacing, setPlacing] = useState<(Placing & { symbol: string }) | null>(null);
  // Beside the candles where there is room for it, and on asking anywhere.
  const railOpen = drawRailOpen || (wide && !secondary && show.tools);
  const placing = heldPlacing?.symbol === symbol ? heldPlacing : null;
  const [placeHint, setPlaceHint] = useState("");
  /** What volume goes back to when it is switched on again. */
  const lastVolume = useRef<Exclude<VolumeDock, "off">>("bottom");

  // Bar Replay
  const [replayActive, setReplayActive] = useState(false);
  const [replayPlaying, setReplayPlaying] = useState(false);
  const [replaySpeedMs, setReplaySpeedMs] = useState(450);
  const [replayCursor, setReplayCursor] = useState(80);
  const [paperPos, setPaperPos] = useState<{ buy: boolean; entry: number } | null>(null);
  const [paperRealized, setPaperRealized] = useState(0);

  // Full Both-Axis Control: X-axis (barsVisible + rightOffset) AND Y-axis (autoScale + manual range)
  const [barsVisible, setBarsVisible] = useState(80);
  const [rightOffset, setRightOffset] = useState(4);
  const [autoScaleY, setAutoScaleY] = useState(true);
  const [manualY, setManualY] = useState<{ min: number; max: number } | null>(null);

  // Pointer & pinch tracking for true 2-axis mobile & desktop control
  const pointersRef = useRef<Map<number, { x: number; y: number }>>(new Map());
  const tagHitsRef = useRef<{ ticket: number; x: number; y: number; w: number; h: number }[]>([]);
  const [closingTicket, setClosingTicket] = useState<number | null>(null);
  const dragRef = useRef<
    | { kind: "plot"; startX: number; startY: number; startOffset: number; startMin: number; startMax: number }
    | { kind: "y-axis"; startY: number; startMin: number; startMax: number }
    | { kind: "x-axis"; startX: number; startBars: number }
    | { kind: "trade-line"; ticket: number; role: "sl" | "tp" }
    | { kind: "alert"; id: string; startY: number }
    | { kind: "drawing"; from: ChartDrawing; point: number; startX: number; startY: number; moved: boolean }
    | null
  >(null);
  const [compareSymbol, setCompareSymbol] = useState("");
  const [compareBars, setCompareBars] = useState<CandleBar[]>([]);
  const [compareFailed, setCompareFailed] = useState(false);
  useEffect(() => {
    setCompareBars([]);
    setCompareFailed(false);
    if (!compareSymbol || compareSymbol === symbol || !loadCompare) return;
    let alive = true;
    const load = () =>
      loadCompare(compareSymbol, timeframe).then(
        (b) => {
          if (!alive) return;
          setCompareBars(b);
          setCompareFailed(b.length === 0);
        },
        () => alive && setCompareFailed(true),
      );
    void load();
    const id = window.setInterval(load, 30_000);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [compareSymbol, symbol, timeframe, loadCompare]);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  // What this chart last took from, or sent to, the shared settings. Anything
  // different from it is the user's own change and is sent.
  const syncedLive = useRef<LiveChart>(DEFAULT_LIVE);
  const syncedDrawings = useRef<{ market: string; list: ChartDrawing[] }>({ market: marketKey(symbol), list: [] });
  const live = useMemo<LiveChart>(
    () => ({ overlays, oscPane, volumeDock, volumeBox, studyBoxes, tradeBar, style, scaleMode, compare: compareSymbol, studies, settings, hidden, show }),
    [overlays, oscPane, volumeDock, volumeBox, studyBoxes, tradeBar, style, scaleMode, compareSymbol, studies, settings, hidden, show],
  );
  const unsent = useRef({ live, drawings });
  unsent.current = { live, drawings };
  const onSharedRef = useRef(onShared);
  onSharedRef.current = onShared;
  const sendShared = useCallback(() => {
    const send = onSharedRef.current;
    if (!send) return;
    const now = unsent.current;
    const was = syncedLive.current;
    const drew = syncedDrawings.current;
    if (same(now.live, was) && same(now.drawings, drew.list)) return;
    syncedLive.current = now.live;
    syncedDrawings.current = { market: drew.market, list: now.drawings };
    send((latest) => writeDrawings(writeLive(latest, was, now.live), drew.market, drew.list, now.drawings));
  }, []);
  const market = marketKey(symbol);
  useEffect(() => {
    if (!shared) return;
    // The last market's drawings, and any change still waiting, go first.
    const moved = syncedDrawings.current.market !== market;
    if (
      moved ||
      !same(unsent.current.live, syncedLive.current) ||
      !same(unsent.current.drawings, syncedDrawings.current.list)
    ) {
      sendShared();
      if (!moved) return;
    } else {
      const next = readLive(shared);
      if (!same(next, syncedLive.current)) {
        syncedLive.current = next;
        setOverlays(next.overlays);
        setOscPane(next.oscPane);
        setVolumeDock(next.volumeDock);
        setVolumeBox(next.volumeBox);
        setStudyBoxes(next.studyBoxes);
        setTradeBar(next.tradeBar);
        setStyle(next.style);
        setScaleMode(next.scaleMode);
        setCompareSymbol(next.compare);
        setStudies(next.studies);
        setSettings(next.settings);
        setHidden(next.hidden);
        setShow(next.show);
      }
    }
    const list = readDrawings(shared, market);
    if (moved || !same(list, syncedDrawings.current.list)) {
      syncedDrawings.current = { market, list };
      unsent.current = { ...unsent.current, drawings: list };
      setDrawings(list);
      setUndoStack([]);
      setRedoStack([]);
      setPendingPts([]);
    }
  }, [shared, market, sendShared]);
  useEffect(() => {
    if (!shared) return;
    const id = window.setTimeout(sendShared, 800);
    return () => window.clearTimeout(id);
  }, [shared, live, drawings, sendShared]);
  useEffect(() => sendShared, [sendShared]);
  const selected = (show.drawings && drawings.find((d) => d.id === selectedId)) || null;
  const pinchRef = useRef<{
    startDistX: number;
    startDistY: number;
    startDist: number;
    startBars: number;
    startMin: number;
    startMax: number;
  } | null>(null);
  const lastTapRef = useRef<{ zone: string; at: number }>({ zone: "", at: 0 });

  // Every price on this chart is printed with the symbol's own digits, as on Android.
  const guessedDigits = useMemo(() => (digits === undefined ? digitsFromBars(bars) : 0), [digits, bars]);
  const priceDigits = digits ?? guessedDigits;
  const closingTrade = closingTicket === null ? null : (liveTrades.find((t) => t.ticket === closingTicket) ?? null);
  const fmtPrice = useCallback((p: number) => formatPrice(p, priceDigits), [priceDigits]);

  const activeBars = useMemo(() => {
    let sliced = replayActive ? bars.slice(0, Math.max(10, Math.min(bars.length, replayCursor))) : bars;
    if (!replayActive && replayCutoffTime !== null && replayCutoffTime !== undefined) {
      const cut = sliced.filter((b) => b.time <= replayCutoffTime);
      if (cut.length > 0) sliced = cut;
    }
    if (style === "heikin_ashi") return computeHeikinAshi(sliced);
    if (style === "renko") return computeRenko(sliced);
    if (style === "range") return computeRangeBars(sliced);
    return sliced;
  }, [bars, replayActive, replayCursor, replayCutoffTime, style]);

  useEffect(() => {
    if (!onReplayTimeChange) return;
    if (!replayActive) {
      onReplayTimeChange(null);
      return;
    }
    const last = bars[Math.max(0, Math.min(bars.length - 1, replayCursor - 1))];
    onReplayTimeChange(last?.time ?? null);
  }, [replayActive, replayCursor, bars, onReplayTimeChange]);

  // Reset both axes cleanly when switching symbol or timeframe
  useEffect(() => {
    setRightOffset(4);
    setAutoScaleY(true);
    setManualY(null);
    setPendingPts([]);
    setCrosshair(null);
  }, [symbol, timeframe]);

  // On the chart is one thing, drawn is another: these are what is drawn.
  const seen = useMemo(
    () => Object.fromEntries(Object.entries(overlays).map(([k, on]) => [k, on && !hidden.includes(k)])) as unknown as OverlayFlags,
    [overlays, hidden],
  );
  const seenOsc: OscillatorPane = hidden.includes(oscPane) ? "none" : oscPane;
  const seenVolume: VolumeDock = hidden.includes("volume") ? "off" : volumeDock;
  const seenStudies = useMemo(() => studies.filter((k) => !hidden.includes(k)), [studies, hidden]);
  const pineOverlays = useMemo(() => allPineOverlays.filter((o) => !o.id || !hidden.includes(`script:${o.id}`)), [allPineOverlays, hidden]);
  const shownTrades = show.trades ? liveTrades : NO_TRADES;
  const shownDrawings = show.drawings ? drawings : NO_DRAWINGS;
  const shownAlerts = show.alerts ? alertLines : NO_ALERTS;
  useEffect(() => {
    if (volumeDock !== "off") lastVolume.current = volumeDock;
  }, [volumeDock]);

  // Indicator computations (memoized)
  const ema20 = useMemo(() => (seen.ema20 ? computeEMA(activeBars, ownSpec(settings, "ema20").period!) : null), [activeBars, seen.ema20, settings]);
  const ema50 = useMemo(() => (seen.ema50 ? computeEMA(activeBars, ownSpec(settings, "ema50").period!) : null), [activeBars, seen.ema50, settings]);
  const ema200 = useMemo(() => (seen.ema200 ? computeEMA(activeBars, ownSpec(settings, "ema200").period!) : null), [activeBars, seen.ema200, settings]);
  const sma20 = useMemo(() => (seen.sma20 ? computeSMA(activeBars, ownSpec(settings, "sma20").period!) : null), [activeBars, seen.sma20, settings]);
  const bb = useMemo(() => (seen.bollinger ? computeBollinger(activeBars, ownSpec(settings, "bollinger").period, ownSpec(settings, "bollinger").deviations) : null), [activeBars, seen.bollinger, settings]);
  const vwap = useMemo(() => (seen.vwap ? computeVWAP(activeBars) : null), [activeBars, seen.vwap]);
  const supertrend = useMemo(() => (seen.supertrend ? computeSuperTrend(activeBars, ownSpec(settings, "supertrend").period, ownSpec(settings, "supertrend").multiplier) : null), [activeBars, seen.supertrend, settings]);
  const sessionLevels = useMemo(() => (seen.levels ? computeSessionLevels(activeBars) : null), [activeBars, seen.levels]);
  const rsi = useMemo(() => (seenOsc === "rsi" ? computeRSI(activeBars, ownSpec(settings, "rsi").period) : null), [activeBars, seenOsc, settings]);
  const macd = useMemo(() => (seenOsc === "macd" ? computeMACD(activeBars, ownSpec(settings, "macd").fast, ownSpec(settings, "macd").slow, ownSpec(settings, "macd").signal) : null), [activeBars, seenOsc, settings]);
  const atr = useMemo(() => (seenOsc === "atr" ? computeATR(activeBars, ownSpec(settings, "atr").period) : null), [activeBars, seenOsc, settings]);

  const { engine: studyEngine, unavailable: studiesUnavailable } = useStudyEngine(studies.length > 0 || drawer === "indicators");
  const { drawn: drawnStudies, failed: failedStudies } = useDrawnStudies(studyEngine, seenStudies, activeBars, `${symbol} ${timeframe} ${style}`, replayActive, settings);
  const priceStudies = useMemo(() => drawnStudies.filter((s) => s.pane === "price"), [drawnStudies]);
  const subStudies = useMemo(() => drawnStudies.filter((s) => s.pane === "sub"), [drawnStudies]);
  // Taking one off, or putting it on, forgets that it was hidden.
  const unhide = (key: string) => setHidden((l) => (l.includes(key) ? l.filter((k) => k !== key) : l));
  const toggleHidden = (key: string) => setHidden((l) => (l.includes(key) ? l.filter((k) => k !== key) : [...l, key].sort()));
  const toggleStudy = (key: string) => {
    unhide(key);
    setStudies((l) => (l.includes(key) ? l.filter((k) => k !== key) : [...l, key].sort()));
  };
  const pickOsc = (pane: OscillatorPane) => {
    unhide(pane);
    setOscPane(pane);
  };
  const pickVolume = (dock: VolumeDock) => {
    unhide("volume");
    setVolumeDock(dock);
  };
  const studyGroups = useMemo(() => {
    const q = studyFilter.trim().toLowerCase();
    const groups = new Map<string, StudyInfo[]>();
    for (const s of studyEngine?.catalogue ?? []) {
      if (!studies.includes(s.key) && (!s.listed || OWN_STUDIES.includes(s.key))) continue;
      if (q && !`${s.name} ${s.about} ${s.group}`.toLowerCase().includes(q)) continue;
      groups.set(s.group, [...(groups.get(s.group) ?? []), s]);
    }
    return [...groups];
  }, [studyEngine, studyFilter, studies]);

  useEffect(() => {
    if (!replayActive || !replayPlaying) return;
    const t = setInterval(() => {
      setReplayCursor((c) => {
        if (c >= bars.length) {
          setReplayPlaying(false);
          return bars.length;
        }
        return c + 1;
      });
    }, replaySpeedMs);
    return () => clearInterval(t);
  }, [replayActive, replayPlaying, replaySpeedMs, bars.length]);

  useEffect(() => {
    const gpuCanvas = gpuCanvasRef.current;
    if (!gpuCanvas) return;
    const renderer = WebGL2QuadRenderer.create(gpuCanvas);
    gpuRendererRef.current = renderer;
    setGpuActive(Boolean(renderer?.isActive));
    return () => {
      renderer?.dispose();
      gpuRendererRef.current = null;
      setGpuActive(false);
    };
  }, []);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const update = () => {
      if (el.clientWidth > 0 && el.clientHeight > 0) {
        setSize({ width: el.clientWidth, height: el.clientHeight });
      }
    };
    update();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, [fullscreen, railOpen, replayActive]);

  // Keyboard shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === "Escape") {
        setPendingPts([]);
        setTool("move");
        setPlacing(null);
        setPlaceHint("");
        setSelectedId(null);
        setDrawer("none");
        if (fullscreen) setFullscreen(false);
      } else if (selected && (e.key === "Delete" || e.key === "Backspace")) {
        e.preventDefault();
        deleteDrawing(selected.id);
      } else if (e.key === "Enter" && tool === "path" && pendingPts.length > 1) {
        e.preventDefault();
        finishDrawing(pendingPts);
      } else if (e.altKey && e.key.toLowerCase() === "h") {
        e.preventDefault();
        setDrawRailOpen(true);
        setTool("hline");
        setPendingPts([]);
      } else if (e.altKey && e.key.toLowerCase() === "t") {
        e.preventDefault();
        setDrawRailOpen(true);
        setTool("trend_line");
        setPendingPts([]);
      } else if (e.altKey && e.key.toLowerCase() === "r") {
        e.preventDefault();
        setAutoScaleY(true);
        setManualY(null);
        setBarsVisible(80);
        setRightOffset(4);
      } else if (e.altKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        setScaleMode((m) => (m === "log" ? "linear" : "log"));
      } else if (e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setScaleMode((m) => (m === "percent" ? "linear" : "percent"));
      } else if (e.altKey && e.key.toLowerCase() === "i") {
        e.preventDefault();
        setScaleMode((m) => (m === "inverted" ? "linear" : "inverted"));
      } else if (!e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "m") {
        e.preventDefault();
        setMagnetMode((m) => nextMagnetMode(m));
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        setUndoStack((u) => {
          const prev = u[u.length - 1];
          if (!prev) return u;
          setRedoStack((r) => [...r, drawings]);
          setDrawings(prev);
          return u.slice(0, -1);
        });
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        setRedoStack((r) => {
          const next = r[r.length - 1];
          if (!next) return r;
          setUndoStack((u) => [...u, drawings]);
          setDrawings(next);
          return r.slice(0, -1);
        });
      } else if (e.key === " " && replayActive) {
        e.preventDefault();
        setReplayPlaying((p) => !p);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [drawings, replayActive, fullscreen, selected, tool, pendingPts]);

  const width = size.width;
  const height = size.height;
  const axisW = width < 480 ? 64 : 68;
  const timeH = 24;
  // Every lower study, in order: the built-in one first. One with a box is on the candles.
  const lowerPanes = useMemo(
    () => [
      ...(seenOsc === "none" ? [] : [{ key: seenOsc as string, name: seenOsc.toUpperCase(), study: null }]),
      ...subStudies.filter((s) => s.key !== seenOsc).map((s) => ({ key: s.key, name: s.name || s.key, study: s })),
    ],
    [seenOsc, subStudies],
  );
  const ownPanes = lowerPanes.filter((p) => !studyBoxes[p.key]);
  const wantedPanes = ownPanes.length;
  const { count: shownPanes, each: oscEach } = panes(wantedPanes, height, timeH);
  const oscH = shownPanes * oscEach;
  const plotW = Math.max(100, width - axisW);
  const plotH = Math.max(160, height - timeH - oscH);

  const pinePanes = pineOverlays.filter((o) => !o.overlay);
  const pineH = Math.max(64, Math.min(156, Math.round(plotH * 0.24)));
  const pineOwn: ChartBox = { x: 0, y: 1 - pineH / plotH, w: 1, h: pineH / plotH };
  // Custom scripts that are not on the price share one box.
  const pinePaneBox = useMemo(() => studyBoxes.pine ?? null, [studyBoxes]);
  const placeStudy = (key: string, box: ChartBox | null) =>
    setStudyBoxes(({ [key]: _, ...rest }) => (box ? { ...rest, [key]: box } : rest));
  const removeStudy = (key: string) => {
    placeStudy(key, null);
    setBoxSelected(null);
    unhide(key);
    if (key === oscPane) setOscPane("none");
    else setStudies((l) => l.filter((k) => k !== key));
  };
  /** Takes a study out of its pane. `at` is where it was dropped; without it, it lands clear of the others. */
  const liftStudy = (key: string, at: { x: number; y: number } | null) => {
    const box = firstBox(Object.keys(studyBoxes).length);
    // Its name is at the top right, and that is what was held.
    // Its own pane closes, so the candles it lands on are taller than they are now.
    const tall = Math.max(160, height - timeH - (shownPanes - 1) * oscEach);
    if (at) {
      box.x = Math.max(0, Math.min(1 - box.w, (at.x + 40) / plotW - box.w));
      box.y = Math.max(0, Math.min(1 - box.h, at.y / tall));
    }
    placeStudy(key, box);
    setBoxSelected(key);
  };

  const canOrder = Boolean(orders) && !replayActive;
  const lots = orders ? brokerLots(chosenLots?.symbol === symbol ? chosenLots.lots : orders.terms.volumeMin, orders.terms) : 0;
  const barPlace: TradeBarPlace = tradeBar ?? (width < 700 ? "bottom" : "top");

  const firstVisible = Math.max(0, activeBars.length - barsVisible + rightOffset);
  const barW = plotW / Math.max(10, barsVisible);
  const barSeconds = TIMEFRAMES.find((t) => t.id === timeframe)?.seconds ?? 60;

  // The time left in the bar moves even when the price does not.
  const [clock, setClock] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    if (replayActive) return;
    const id = window.setInterval(() => setClock(Math.floor(Date.now() / 1000)), 1000);
    return () => window.clearInterval(id);
  }, [replayActive]);
  const lastOpen = bars[bars.length - 1]?.time ?? 0;
  // Nothing to count down to while the market is shut.
  const countdown =
    show.countdown && !replayActive && lastOpen > 0 && clock < lastOpen + 2 * barSeconds
      ? barCountdown(lastOpen, barSeconds, clock)
      : "";
  const visStart = Math.max(0, Math.floor(firstVisible));
  const visEnd = Math.min(activeBars.length - 1, Math.ceil(firstVisible + barsVisible));

  const compare = useMemo(
    () =>
      compareBars.length > 0 && compareSymbol !== symbol && !hidden.includes("compare")
        ? compareLine(activeBars, compareBars, Math.max(0, visStart))
        : null,
    [activeBars, compareBars, compareSymbol, symbol, visStart, hidden],
  );
  const autoRange = useMemo(() => {
    let lo = Infinity;
    let hi = -Infinity;
    for (let i = visStart; i <= visEnd; i++) {
      const b = activeBars[i];
      if (!b) continue;
      if (b.low < lo) lo = b.low;
      if (b.high > hi) hi = b.high;
      if (bb) {
        const u = bb.upper[i];
        const l = bb.lower[i];
        if (u !== null && u !== undefined && u > hi) hi = u;
        if (l !== null && l !== undefined && l < lo) lo = l;
      }
      if (supertrend) {
        const s = supertrend[i]?.value;
        if (s !== null && s !== undefined) {
          if (s > hi) hi = s;
          if (s < lo) lo = s;
        }
      }
      for (const st of priceStudies) {
        // Bands and trends stay in view. Levels may sit far from the candles.
        st.lines.forEach((l, n) => {
          const v = l.values[i];
          if (st.key === "pivots" || typeof v !== "number" || !FITTED.includes(st.roles[n] ?? "main")) return;
          lo = Math.min(lo, v);
          hi = Math.max(hi, v);
        });
      }
    }
    if (compare) {
      for (let i = visStart; i <= visEnd; i++) {
        const v = compare.values[i];
        if (typeof v !== "number") continue;
        lo = Math.min(lo, v);
        hi = Math.max(hi, v);
      }
    }
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) return { minP: 0, maxP: 1 };
    const pad = Math.max((hi - lo) * 0.1, 1e-6);
    return { minP: lo - pad, maxP: hi + pad };
  }, [activeBars, visStart, visEnd, bb, supertrend, compare, priceStudies]);

  const minP = !autoScaleY && manualY ? manualY.min : autoRange.minP;
  const maxP = !autoScaleY && manualY ? manualY.max : autoRange.maxP;

  const oneClick = Boolean(orders) && oneClickFor === orders?.account;
  useSizeReady(oneClick ? orders?.ask : undefined, symbol, lots);
  const setOneClick = (account: string) => {
    setOneClickFor(account);
    setAskOneClick(false);
    try {
      window.localStorage.setItem(ONE_CLICK_KEY, account);
    } catch {
      // Private windows may refuse. It then lasts until the page closes.
    }
  };
  /** Sends without asking when 1-click is on and nothing about the order needs a decision. */
  const sendAtOnce = (d: OrderDraft): boolean => {
    if (!oneClick || !orders?.quote || draftProblem(d, orders.quote, orders.terms, orders.stopRule)) return false;
    setDraft(null);
    void orders.send(orderCommand(d), true);
    return true;
  };
  const startOrder = (side: Side, price: number | null): OrderDraft | undefined => {
    if (!orders || orders.blocked || orders.waiting || !orders.quote) return;
    setAxisMenu(null);
    setBoxSelected(null);
    const bare = newDraft(symbol, side, price, orders.quote, lots, orders.terms.digits);
    const d = orders.stopRule ? addLine(bare, "sl", orders.quote, maxP - minP, orders.terms.digits) : bare;
    setDraft(d);
    return d;
  };
  /** The price of the order picked from "Limit or stop order" was pressed. */
  const placeOrderAt = (x: number, y: number) => {
    if (!placing || !orders?.quote || x > plotW || y > plotH) return;
    const price = yToPrice(y, minP, maxP, plotH, scaleMode);
    if (kindAt(placing.side, price, orders.quote) !== placing.kind) {
      const above = (placing.side === "buy") === (placing.kind === "stop");
      setPlaceHint(`A ${placing.side} ${placing.kind} goes ${above ? "above" : "below"} the price now.`);
      return;
    }
    setPlacing(null);
    setPlaceHint("");
    startOrder(placing.side, price);
  };
  /** Buy or Sell is being dragged: over the candles it is an order at that price, anywhere else it is nothing. */
  const dragOrder = (side: Side, clientX: number, clientY: number) => {
    const at = canvasRef.current?.getBoundingClientRect();
    if (!at || !orders?.quote) return;
    const [x, y] = [clientX - at.left, clientY - at.top];
    if (x < 0 || x > plotW || y < 0 || y > plotH) {
      setDraft(null);
      return;
    }
    const price = yToPrice(y, minP, maxP, plotH, scaleMode);
    if (draggingOrder.current && draft) setDraft(moveLine(draft, "entry", price, orders.terms.digits, orders.quote));
    else startOrder(side, price);
    draggingOrder.current = true;
  };
  const buySell = canOrder && orders && barPlace !== "hidden" && (
    <TradeBar
      place={barPlace}
      bottom={height - plotH + 8}
      orders={orders}
      lots={lots}
      price={fmtPrice}
      onLots={(n) => {
        setChosenLots({ symbol, lots: n });
        if (draft) setDraft({ ...draft, lots: n });
      }}
      oneClick={oneClick}
      onOneClick={() => (oneClick ? setOneClick("") : setAskOneClick(true))}
      onPress={(side) => {
        const d = startOrder(side, null);
        // A stop the rule put there is a starting point, so the trader sets it before it goes.
        if (d && !orders.stopRule) sendAtOnce(d);
      }}
      onDrag={dragOrder}
      onDrop={(kept) => {
        draggingOrder.current = false;
        if (!kept) setDraft(null);
        else if (draft && !orders.stopRule) sendAtOnce(draft);
      }}
    />
  );

  const xOfIndex = useCallback((idx: number) => (idx - firstVisible) * barW + barW * 0.5, [firstVisible, barW]);
  const indexOfX = useCallback((x: number) => firstVisible + x / barW, [firstVisible, barW]);
  const xOfTime = useCallback(
    (t: number) => {
      if (activeBars.length === 0) return 0;
      const idx = activeBars.findIndex((b) => b.time >= t);
      return xOfIndex(idx >= 0 ? idx : activeBars.length - 1);
    },
    [activeBars, xOfIndex],
  );

  // Drawings may reach past the last candle, so their times keep counting.
  const drawingGeometry = useMemo<DrawingGeometry>(() => {
    const last = activeBars[activeBars.length - 1];
    return {
      xOfTime: (t) =>
        last && t > last.time ? xOfIndex(activeBars.length - 1 + (t - last.time) / barSeconds) : xOfTime(t),
      xOfIndex, minP, maxP, plotW, plotH, scaleMode, bars: activeBars,
    };
  }, [activeBars, barSeconds, xOfIndex, xOfTime, minP, maxP, plotW, plotH, scaleMode]);

  // Hybrid WebGL2 1-draw-call GPU Underlay + Canvas2D HiDPI Overlay render
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
    canvas.width = Math.floor(width * dpr);
    canvas.height = Math.floor(height * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const c = colours;
    const bg = c.background;
    const grid = c.grid;
    const axisBg = c.axisBackground;
    const axisBorder = c.grid;
    const text = c.axisText;
    const up = c.up;
    const down = c.down;
    const accent = c.lastPrice;

    const gpu = gpuRendererRef.current;
    const useGpu = Boolean(gpu?.isActive);
    const gpuBatch = gpuBatchRef.current;
    const gpuLineBatch = gpuLineBatchRef.current;
    if (useGpu) {
      gpuBatch.reset();
      gpuLineBatch.reset();
      ctx.clearRect(0, 0, width, height);
      gpuBatch.pushColor(plotW, 0, axisW, height - timeH, axisBg);
      gpuBatch.pushColor(0, plotH + oscH, plotW, timeH, axisBg);
    } else {
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, width, height);
      // Distinct subtle tint for interactive Y-axis and X-axis strips
      ctx.fillStyle = axisBg;
      ctx.fillRect(plotW, 0, axisW, height - timeH);
      ctx.fillRect(0, plotH + oscH, plotW, timeH);
    }

    const cross = show.crosshair && crosshair && crosshair.x <= plotW && crosshair.y <= plotH ? crosshair : null;
    // Precompute live badge & crosshair Y positions so grid labels NEVER collide with them
    const latest = activeBars[activeBars.length - 1];
    // The current price is the live bid when there is one, else the last close (Android).
    const lastPrice = !replayActive && liveQuote && liveQuote.bid > 0 ? liveQuote.bid : (latest?.close ?? 0);
    const lastBadgeY = lastPrice > 0 ? priceToY(lastPrice, minP, maxP, plotH, scaleMode) : -999;
    const crossBadgeY = cross ? cross.y : -999;

    // Where price is likely to end up, first of all and in one quiet colour: no label, line or X is ever behind it, and
    // it says nothing about up or down.
    if (show.range && likely && latest && !replayActive) {
      for (const { from, to, range } of rangeBoxes(likely.ranges, barSeconds)) {
        // It starts as its last candle ends, which may be part of the way through this chart's candle.
        const start = activeBars.length - 1.5 + (range.at - latest.time) / barSeconds;
        const x0 = Math.max(0, xOfIndex(start + from)), x1 = Math.min(plotW, xOfIndex(start + to));
        if (x1 <= x0) continue;
        for (const [half, alpha] of [[range.half_95, 0.07], [range.half_50, 0.1]] as const) {
          const y0 = Math.max(0, priceToY(range.price + half, minP, maxP, plotH, scaleMode));
          const y1 = Math.min(plotH, priceToY(range.price - half, minP, maxP, plotH, scaleMode));
          if (y1 <= y0) continue;
          ctx.globalAlpha = alpha;
          ctx.fillStyle = text;
          ctx.fillRect(x0, y0, x1 - x0, y1 - y0);
          ctx.globalAlpha = 1;
        }
      }
    }

    // Price grid + right Y-axis labels: round steps and the symbol's digits, the Android rule
    const axis = priceAxis({
      min: minP,
      max: maxP,
      plotHeightPx: plotH,
      lineHeightPx: AXIS_FONT_PX * AXIS_LINE_HEIGHT,
      digits: priceDigits,
    });
    ctx.font = `${AXIS_FONT_PX}px ui-monospace, SFMono-Regular, Menlo, monospace`;
    const basePrice = activeBars[visStart]?.close || 1;
    for (const tick of axis.ticks) {
      const p = tick.value;
      const y = priceToY(p, minP, maxP, plotH, scaleMode);
      if (!(y >= 0 && y <= plotH)) continue;
      if (!show.grid) {
        // Its price still shows on the axis.
      } else if (useGpu) {
        gpuBatch.pushColor(0, y - 0.5, plotW, 1, grid);
      } else {
        ctx.strokeStyle = grid;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(plotW, y);
        ctx.stroke();
      }

      // Skip label if it would collide with the live price pill or crosshair pill
      if ((y > lastBadgeY - 15 && y < lastBadgeY + (countdown ? 15 + AXIS_FONT_PX : 15)) || Math.abs(y - crossBadgeY) < 15) continue;
      if (y < 10 || y > plotH - 6) continue;
      ctx.fillStyle = text;
      const lbl = formatScaleLabel(p, basePrice, scaleMode, tick.text);
      ctx.fillText(lbl, plotW + 5, y + 3.5);
    }

    // Time labels are placed here so the grid's upright lines sit on them, as on Android.
    const timeTicks: { x: number; label: string }[] = [];
    if (activeBars.length > 0) {
      const times = activeBars.map((b) => b.time);
      const visible = plotW / barW;
      const slotsFor = (sample: string) =>
        Math.max(2, Math.floor(plotW / (ctx.measureText(sample).width * 1.35)));
      let step = niceTimeStep((visible * barSeconds) / slotsFor("00:00"), barSeconds);
      const slots = slotsFor(step >= 86_400 ? "00 MMM" : "00:00");
      step = niceTimeStep((visible * barSeconds) / slots, barSeconds);
      const from = timeOfIndex(times, barSeconds, firstVisible);
      const to = timeOfIndex(times, barSeconds, firstVisible + visible);
      let lastRight = -Infinity;
      for (const tick of timeAxisTicks(from, to, step, slots + 4, (t) => openAt(times, barSeconds, t))) {
        const x = xOfIndex(indexOfTime(times, barSeconds, tick.time));
        if (x < 0 || x > plotW) continue;
        const label = fmtTimeLabel(tick.time, step >= 86_400 || tick.startsDay ? "D1" : timeframe);
        const half = ctx.measureText(label).width / 2;
        if (x - half < 2 || x + half > plotW - 2 || x - half < lastRight + 10) continue;
        timeTicks.push({ x, label });
        lastRight = x + half;
      }
    }
    if (useGpu) {
      for (const t of show.grid ? timeTicks : []) {
        gpuBatch.pushColor(t.x - 0.5, 0, 1, plotH, grid);
      }
      gpuBatch.pushColor(plotW - 0.5, 0, 1, height, axisBorder);
      gpuBatch.pushColor(0, plotH - 0.5, width, 1, axisBorder);
    } else {
      ctx.strokeStyle = grid;
      ctx.lineWidth = 1;
      for (const t of show.grid ? timeTicks : []) {
        ctx.beginPath();
        ctx.moveTo(t.x, 0);
        ctx.lineTo(t.x, plotH);
        ctx.stroke();
      }

      ctx.strokeStyle = axisBorder;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(plotW, 0);
      ctx.lineTo(plotW, height);
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(0, plotH);
      ctx.lineTo(width, plotH);
      ctx.stroke();
    }

    // Clip to main price plot
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, plotW, plotH);
    ctx.clip();

    // Volume: bottom histogram OR left/right VPVR with POC
    if (seenVolume === "bottom") {
      let maxVol = 0;
      for (let i = visStart; i <= visEnd; i++) {
        const b = activeBars[i];
        if (!b) continue;
        const v = b.volume ?? 0;
        if (v > maxVol) maxVol = v;
      }
      if (maxVol > 0) {
        const box = volumeBox ?? VOLUME_BOX;
        const boxX = box.x * plotW;
        const boxY = box.y * plotH;
        const boxW = box.w * plotW;
        const boxH = box.h * plotH;
        const boxBottom = boxY + boxH;
        // Bars stay under their own candles: a shorter box shows fewer of them.
        ctx.save();
        ctx.beginPath();
        ctx.rect(boxX, boxY, boxW, boxH);
        ctx.clip();
        const vw = Math.max(1.5, barW * 0.68);
        for (let i = visStart; i <= visEnd; i++) {
          const b = activeBars[i];
          if (!b) continue;
          const v = b.volume ?? 0;
          const h = (v / maxVol) * boxH;
          if (useGpu) {
            gpuBatch.pushClippedColor(xOfIndex(i) - vw / 2, boxBottom - h, vw, h, boxX, boxY, boxW, boxH, b.close >= b.open ? up : down, 0.28);
          } else {
            ctx.fillStyle = b.close >= b.open ? withAlpha(up, 0.28) : withAlpha(down, 0.28);
            ctx.fillRect(xOfIndex(i) - vw / 2, boxBottom - h, vw, h);
          }
        }
        ctx.restore();
      }
    } else if (seenVolume === "left" || seenVolume === "right") {
      const bins = 24;
      const span = Math.max(1e-6, maxP - minP);
      const step = span / bins;
      const vols = new Float64Array(bins);
      for (let i = visStart; i <= visEnd; i++) {
        const b = activeBars[i];
        if (!b) continue;
        const v = b.volume ?? 0;
        const loIdx = Math.max(0, Math.min(bins - 1, Math.floor((b.low - minP) / step)));
        const hiIdx = Math.max(loIdx, Math.min(bins - 1, Math.floor((b.high - minP) / step)));
        const share = v / (hiIdx - loIdx + 1);
        for (let k = loIdx; k <= hiIdx; k++) vols[k]! += share;
      }
      let maxB = 0;
      let pocIdx = 0;
      for (let k = 0; k < bins; k++) {
        const tot = vols[k]!;
        if (tot > maxB) {
          maxB = tot;
          pocIdx = k;
        }
      }
      if (maxB > 0) {
        const maxBarW = Math.min(110, plotW * 0.2);
        for (let k = 0; k < bins; k++) {
          const pLo = minP + k * step;
          const pHi = pLo + step;
          const yA = priceToY(pHi, minP, maxP, plotH, scaleMode);
          const yB = priceToY(pLo, minP, maxP, plotH, scaleMode);
          const yTop = Math.min(yA, yB);
          const rowH = Math.max(1.5, Math.abs(yB - yA) - 1);
          const w = (vols[k]! / maxB) * maxBarW;
          if (useGpu) {
            gpuBatch.pushClippedColor(seenVolume === "left" ? 0 : plotW - w, yTop, w, rowH, 0, 0, plotW, plotH, accent, 0.22);
          } else {
            ctx.fillStyle = withAlpha(accent, 0.22);
            ctx.fillRect(seenVolume === "left" ? 0 : plotW - w, yTop, w, rowH);
          }
        }
        const pocY = priceToY(minP + (pocIdx + 0.5) * step, minP, maxP, plotH, scaleMode);
        ctx.save();
        ctx.strokeStyle = withAlpha(accent, 0.78);
        ctx.setLineDash([6, 4]);
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        ctx.moveTo(0, pocY);
        ctx.lineTo(plotW, pocY);
        ctx.stroke();
        ctx.restore();
      }
    }

    // Previous-day high and low, and the day's open: the Android level style
    // (PeriodLevels.kt drawLevels). A solid line in the day colour, and at the
    // right edge a dark tag with a coloured bar carrying the name and price.
    if (sessionLevels) {
      const lvlDefs: { price: number | null; label: string; minor: boolean }[] = [
        { price: sessionLevels.pdh, label: "PDH", minor: false },
        { price: sessionLevels.pdl, label: "PDL", minor: false },
        { price: sessionLevels.dayOpen, label: "DO", minor: true },
      ];
      const shown = lvlDefs
        .filter(
          (lv): lv is { price: number; label: string; minor: boolean } =>
            lv.price !== null && lv.price >= minP && lv.price <= maxP,
        )
        .sort((a, b) => a.price - b.price);
      const levelFontPx = 10;
      let lastLabelY = Number.NaN;
      ctx.save();
      ctx.font = `bold ${levelFontPx}px system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;
      for (const lv of shown) {
        const y = priceToY(lv.price, minP, maxP, plotH, scaleMode);
        ctx.strokeStyle = withAlpha(c.levelDay, 0.9);
        ctx.lineWidth = lv.minor ? 1 : 1.6;
        ctx.setLineDash(lv.minor ? [6, 6] : []);
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(plotW, y);
        ctx.stroke();
        ctx.setLineDash([]);
        // Labels that would sit on top of each other: the first one wins.
        if (!Number.isNaN(lastLabelY) && Math.abs(lastLabelY - y) < levelFontPx * 1.4) continue;
        lastLabelY = y;
        const label = `${lv.label} ${fmtPrice(lv.price)}`;
        const padH = 6;
        const accentW = 3;
        const pillH = levelFontPx + 8;
        const pillW = accentW + padH + ctx.measureText(label).width + padH;
        const left = Math.max(4, plotW - pillW - 6);
        const top = y - pillH / 2;
        ctx.fillStyle = c.levelPill;
        ctx.fillRect(left, top, pillW, pillH);
        ctx.fillStyle = withAlpha(c.levelDay, 0.9);
        ctx.fillRect(left, top, accentW, pillH);
        ctx.strokeStyle = withAlpha(c.levelDay, 0.5);
        ctx.lineWidth = 1;
        ctx.strokeRect(left + 0.5, top + 0.5, pillW - 1, pillH - 1);
        ctx.fillStyle = c.levelPillText;
        ctx.fillText(label, left + accentW + padH, y + levelFontPx * 0.34);
      }
      ctx.restore();
    }

    // Pine bgcolors
    for (const ov of pineOverlays) {
      for (const bgc of ov.bgcolors ?? []) {
        const x = xOfTime(bgc.time) - barW * 0.5;
        ctx.fillStyle = bgc.color;
        ctx.fillRect(x, 0, Math.max(1, barW), plotH);
      }
    }

    const drawLineSeries = (vals: (number | null)[] | null, color: string, lw = 1.5, dash: number[] = []) => {
      if (!vals) return;
      if (useGpu && dash.length === 0) {
        let prevX = Number.NaN;
        let prevY = Number.NaN;
        for (let i = visStart; i <= visEnd; i++) {
          const v = vals[i];
          if (v === null || v === undefined || !Number.isFinite(v)) {
            prevX = Number.NaN;
            continue;
          }
          const x = xOfIndex(i);
          const y = priceToY(v, minP, maxP, plotH, scaleMode);
          if (Number.isFinite(prevX)) {
            gpuLineBatch.pushSegment(prevX, prevY, x, y, lw, color);
          }
          prevX = x;
          prevY = y;
        }
        return;
      }
      ctx.save();
      ctx.strokeStyle = color;
      ctx.lineWidth = lw;
      if (dash.length) ctx.setLineDash(dash);
      ctx.beginPath();
      let started = false;
      for (let i = visStart; i <= visEnd; i++) {
        const v = vals[i];
        if (v === null || v === undefined || !Number.isFinite(v)) {
          started = false;
          continue;
        }
        const x = xOfIndex(i);
        const y = priceToY(v, minP, maxP, plotH, scaleMode);
        if (!started) {
          ctx.moveTo(x, y);
          started = true;
        } else ctx.lineTo(x, y);
      }
      ctx.stroke();
      ctx.restore();
    };

    if (bb) {
      ctx.save();
      ctx.fillStyle = withAlpha(c.series.bollinger, 0.07);
      ctx.beginPath();
      let started = false;
      for (let i = visStart; i <= visEnd; i++) {
        const u = bb.upper[i];
        if (u === null || u === undefined) continue;
        const x = xOfIndex(i);
        const y = priceToY(u, minP, maxP, plotH, scaleMode);
        if (!started) {
          ctx.moveTo(x, y);
          started = true;
        } else ctx.lineTo(x, y);
      }
      for (let i = visEnd; i >= visStart; i--) {
        const l = bb.lower[i];
        if (l === null || l === undefined) continue;
        ctx.lineTo(xOfIndex(i), priceToY(l, minP, maxP, plotH, scaleMode));
      }
      if (started) {
        ctx.closePath();
        ctx.fill();
      }
      ctx.restore();
      drawLineSeries(bb.upper, withAlpha(c.series.bollinger, 0.65), 1.1);
      drawLineSeries(bb.mid, withAlpha(c.series.bollinger, 0.45), 1, [3, 3]);
      drawLineSeries(bb.lower, withAlpha(c.series.bollinger, 0.65), 1.1);
    }

    // Price series (candles/wicks/bars packed into the 1-draw-call WebGL2 QuadBatch when active)
    if (style === "tpo") {
      // Render faint candles + TPO Market Profile (POC, VAH, VAL, Initial Balance)
      const bodyW = Math.max(2, Math.min(14, barW * 0.55));
      for (let i = visStart; i <= visEnd; i++) {
        const b = activeBars[i];
        if (!b) continue;
        const x = xOfIndex(i);
        const yO = priceToY(b.open, minP, maxP, plotH, scaleMode);
        const yC = priceToY(b.close, minP, maxP, plotH, scaleMode);
        const yH = priceToY(b.high, minP, maxP, plotH, scaleMode);
        const yL = priceToY(b.low, minP, maxP, plotH, scaleMode);
        const col = b.close >= b.open ? up : down;
        if (useGpu) {
          const wTop = Math.min(yH, yL);
          const wH = Math.max(1, Math.abs(yL - yH));
          gpuBatch.pushClippedColor(x - 0.5, wTop, 1, wH, 0, 0, plotW, plotH, col, 0.45);
          gpuBatch.pushClippedColor(x - bodyW / 2, Math.min(yO, yC), bodyW, Math.max(1.2, Math.abs(yC - yO)), 0, 0, plotW, plotH, col, 0.45);
        } else {
          ctx.strokeStyle = withAlpha(col, 0.45);
          ctx.fillStyle = ctx.strokeStyle;
          ctx.lineWidth = 1;
          ctx.beginPath();
          ctx.moveTo(x, yH);
          ctx.lineTo(x, yL);
          ctx.stroke();
          ctx.fillRect(x - bodyW / 2, Math.min(yO, yC), bodyW, Math.max(1.2, Math.abs(yC - yO)));
        }
      }
      const tpo = buildTpoProfile(activeBars.slice(visStart, visEnd + 1));
      if (tpo) {
        ctx.save();
        const maxBarW = Math.min(plotW * 0.34, 180);
        const rowH = Math.max(4, Math.min(14, plotH / Math.max(12, tpo.levels.length)));
        for (const lvl of tpo.levels) {
          const ly = priceToY(lvl.price, minP, maxP, plotH, scaleMode);
          const w = (lvl.tpoCount / Math.max(1, tpo.maxTpo)) * maxBarW;
          const inVa = lvl.price >= tpo.val && lvl.price <= tpo.vah;
          ctx.fillStyle =
            lvl.price === tpo.poc
              ? withAlpha(accent, 0.72)
              : inVa
                ? withAlpha(c.series.valueArea, 0.34)
                : withAlpha(c.series.neutral, 0.2);
          ctx.fillRect(4, ly - rowH / 2, w, Math.max(2, rowH - 1));
        }
        // Horizontal POC, VAH, VAL lines
        const drawTpoLine = (p: number, col: string, lbl: string) => {
          const y = priceToY(p, minP, maxP, plotH, scaleMode);
          ctx.strokeStyle = col;
          ctx.setLineDash([4, 3]);
          ctx.lineWidth = 1.2;
          ctx.beginPath();
          ctx.moveTo(0, y);
          ctx.lineTo(plotW, y);
          ctx.stroke();
          ctx.fillStyle = col;
          ctx.font = "bold 10px ui-monospace, SFMono-Regular, Menlo, monospace";
          ctx.fillText(`${lbl} ${fmtPrice(p)}`, 8, y - 3);
        };
        drawTpoLine(tpo.vah, c.series.valueArea, "VAH");
        drawTpoLine(tpo.poc, accent, "POC");
        drawTpoLine(tpo.val, c.series.valueArea, "VAL");
        ctx.restore();
      }
    } else if (style === "line" || style === "area") {
      ctx.beginPath();
      let started = false;
      let firstX = 0;
      let lastX = 0;
      for (let i = visStart; i <= visEnd; i++) {
        const b = activeBars[i];
        if (!b) continue;
        const x = xOfIndex(i);
        const y = priceToY(b.close, minP, maxP, plotH, scaleMode);
        if (!started) {
          ctx.moveTo(x, y);
          firstX = x;
          started = true;
        } else ctx.lineTo(x, y);
        lastX = x;
      }
      if (started) {
        ctx.strokeStyle = accent;
        ctx.lineWidth = 2;
        ctx.stroke();
        if (style === "area") {
          ctx.lineTo(lastX, plotH);
          ctx.lineTo(firstX, plotH);
          ctx.closePath();
          ctx.fillStyle = withAlpha(accent, 0.14);
          ctx.fill();
        }
      }
    } else {
      // Android's candle: a 1px wick, a body 0.7 of the bar's width, both
      // filled in the direction's colour. "Hollow" outlines the rising body,
      // so direction also reads without colour. Below 3px a bar is its wick.
      const derived = style === "heikin_ashi" || style === "renko" || style === "range";
      const bodyW = Math.max(1, barW * (derived ? 0.72 : 0.7));
      const thin = barW < 3 && !derived;
      for (let i = visStart; i <= visEnd; i++) {
        const b = activeBars[i];
        if (!b) continue;
        const x = xOfIndex(i);
        const yO = priceToY(b.open, minP, maxP, plotH, scaleMode);
        const yC = priceToY(b.close, minP, maxP, plotH, scaleMode);
        const yH = priceToY(b.high, minP, maxP, plotH, scaleMode);
        const yL = priceToY(b.low, minP, maxP, plotH, scaleMode);
        const isUp = b.close >= b.open;
        const col = isUp ? up : down;
        if (useGpu) {
          const wickW = style === "bars" ? 1.5 : 1;
          const wTop = Math.min(yH, yL);
          const wH = Math.max(1, Math.abs(yL - yH));
          gpuBatch.pushClippedColor(x - wickW * 0.5, wTop, wickW, wH, 0, 0, plotW, plotH, col);
          if (style === "bars") {
            const tick = Math.max(2, barW * 0.35);
            gpuBatch.pushClippedColor(x - tick, yO - 0.75, tick, 1.5, 0, 0, plotW, plotH, col);
            gpuBatch.pushClippedColor(x, yC - 0.75, tick, 1.5, 0, 0, plotW, plotH, col);
          } else if (!thin) {
            const top = Math.min(yO, yC);
            const h = Math.max(1, Math.abs(yC - yO));
            if (style === "hollow" && isUp) {
              gpuBatch.pushHollowClipped(x - bodyW / 2, top, bodyW, h, 1.4, 0, 0, plotW, plotH, bg, col);
            } else {
              gpuBatch.pushClippedColor(x - bodyW / 2, top, bodyW, h, 0, 0, plotW, plotH, col);
            }
          }
        } else {
          ctx.strokeStyle = col;
          ctx.fillStyle = col;
          ctx.lineWidth = style === "bars" ? 1.5 : 1;
          ctx.beginPath();
          ctx.moveTo(x, yH);
          ctx.lineTo(x, yL);
          ctx.stroke();
          if (style === "bars") {
            const tick = Math.max(2, barW * 0.35);
            ctx.beginPath();
            ctx.moveTo(x - tick, yO);
            ctx.lineTo(x, yO);
            ctx.moveTo(x, yC);
            ctx.lineTo(x + tick, yC);
            ctx.stroke();
          } else if (!thin) {
            const top = Math.min(yO, yC);
            const h = Math.max(1, Math.abs(yC - yO));
            if (style === "hollow" && isUp) {
              // The wick stops at the body so the outline stays empty.
              ctx.fillStyle = bg;
              ctx.fillRect(x - bodyW / 2, top, bodyW, h);
              ctx.lineWidth = 1.4;
              ctx.strokeRect(x - bodyW / 2, top, bodyW, h);
            } else {
              ctx.fillRect(x - bodyW / 2, top, bodyW, h);
            }
          }
        }
      }
    }

    drawLineSeries(ema20, c.series.ema20, 1.5);
    drawLineSeries(ema50, c.series.ema50, 1.5);
    drawLineSeries(ema200, c.series.ema200, 1.6);
    drawLineSeries(sma20, c.series.sma20, 1.3, [4, 3]);
    drawLineSeries(vwap, c.series.vwap, 1.6);

    if (supertrend) {
      if (useGpu) {
        for (let i = Math.max(1, visStart); i <= visEnd; i++) {
          const prev = supertrend[i - 1];
          const cur = supertrend[i];
          if (!prev || !cur || prev.value === null || cur.value === null) continue;
          if (prev.dir !== cur.dir) continue;
          gpuLineBatch.pushSegment(
            xOfIndex(i - 1),
            priceToY(prev.value, minP, maxP, plotH, scaleMode),
            xOfIndex(i),
            priceToY(cur.value, minP, maxP, plotH, scaleMode),
            1.8,
            cur.dir === 1 ? up : down,
          );
        }
      } else {
        ctx.save();
        ctx.lineWidth = 1.8;
        for (let i = Math.max(1, visStart); i <= visEnd; i++) {
          const prev = supertrend[i - 1];
          const cur = supertrend[i];
          if (!prev || !cur || prev.value === null || cur.value === null) continue;
          if (prev.dir !== cur.dir) continue;
          ctx.strokeStyle = cur.dir === 1 ? up : down;
          ctx.beginPath();
          ctx.moveTo(xOfIndex(i - 1), priceToY(prev.value, minP, maxP, plotH, scaleMode));
          ctx.lineTo(xOfIndex(i), priceToY(cur.value, minP, maxP, plotH, scaleMode));
          ctx.stroke();
        }
        ctx.restore();
      }
    }

    const studyPlot: StudyPlot = { from: visStart, to: visEnd, width: plotW, barW, x: xOfIndex, xTime: xOfTime };
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, plotW, plotH);
    ctx.clip();
    for (const st of priceStudies) drawPriceStudy(ctx, st, studyPlot, (v) => priceToY(v, minP, maxP, plotH, scaleMode), c);
    ctx.restore();

    // A lower study, in a pane under the candles or in a box on them. Its candles
    // stay where they are on the time axis, so a shorter box shows fewer.
    const boxRect = (b: ChartBox) => ({ x: b.x * plotW, y: b.y * plotH, w: b.w * plotW, h: b.h * plotH });
    const drawLower = (p: (typeof lowerPanes)[number], rect: PaneRect) => {
      const from = Math.max(visStart, Math.floor(indexOfX(rect.x)) - 1);
      const to = Math.min(visEnd, Math.ceil(indexOfX(rect.x + rect.w)));
      if (p.study) {
        drawPaneStudy(ctx, p.study, { ...studyPlot, from, to, latest: visEnd }, rect, axisW, c);
        return;
      }
      // The figure is always the newest on screen, even when the box stops short of it.
      const newest = (list: (number | null)[]) => list.slice(0, visEnd + 1).findLast((v) => v !== null && v !== undefined) ?? null;
      const paneTop = rect.y;
      ctx.save();
      ctx.setLineDash([]);
      drawPaneBack(ctx, rect, axisW, c);
      if (!rect.boxed) {
        ctx.beginPath();
        ctx.moveTo(0, paneTop + rect.h);
        ctx.lineTo(width, paneTop + rect.h);
        ctx.stroke();
      }
      ctx.save();
      ctx.beginPath();
      ctx.rect(rect.x, rect.y, rect.w, rect.h);
      ctx.clip();
      if (seenOsc === "rsi" && rsi) {
        const yRsi = (v: number) => paneTop + 12 + ((100 - v) / 100) * (rect.h - 20);
        ctx.fillStyle = withAlpha(c.series.rsi, 0.08);
        ctx.fillRect(rect.x, yRsi(70), rect.w, yRsi(30) - yRsi(70));
        ctx.strokeStyle = withAlpha(c.series.neutral, 0.35);
        ctx.setLineDash([3, 4]);
        for (const lvl of [70, 30]) {
          ctx.beginPath();
          ctx.moveTo(rect.x, yRsi(lvl));
          ctx.lineTo(rect.x + rect.w, yRsi(lvl));
          ctx.stroke();
        }
        ctx.setLineDash([]);
        ctx.strokeStyle = c.series.rsi;
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        let started = false;
        for (let i = from; i <= to; i++) {
          const v = rsi[i];
          if (v === null || v === undefined) continue;
          const x = xOfIndex(i);
          const y = yRsi(v);
          if (!started) {
            ctx.moveTo(x, y);
            started = true;
          } else ctx.lineTo(x, y);
        }
        ctx.stroke();
        ctx.fillStyle = c.series.rsi;
        ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
        ctx.fillText(`${ownName(settings, "rsi")} ${newest(rsi)?.toFixed(1) ?? "—"}`, rect.x + 6, paneTop + 12);
      } else if (seenOsc === "macd" && macd) {
        let maxAbs = 1e-6;
        for (let i = from; i <= to; i++) {
          const a = macd.line[i];
          const b = macd.signal[i];
          const h = macd.hist[i];
          if (a !== null && a !== undefined) maxAbs = Math.max(maxAbs, Math.abs(a));
          if (b !== null && b !== undefined) maxAbs = Math.max(maxAbs, Math.abs(b));
          if (h !== null && h !== undefined) maxAbs = Math.max(maxAbs, Math.abs(h));
        }
        const midY = paneTop + rect.h / 2;
        const scale = (rect.h * 0.38) / maxAbs;
        const yM = (v: number) => midY - v * scale;
        ctx.strokeStyle = withAlpha(c.series.neutral, 0.3);
        ctx.beginPath();
        ctx.moveTo(rect.x, midY);
        ctx.lineTo(rect.x + rect.w, midY);
        ctx.stroke();
        const hw = Math.max(1.5, barW * 0.56);
        for (let i = from; i <= to; i++) {
          const h = macd.hist[i];
          if (h === null || h === undefined) continue;
          ctx.fillStyle = h >= 0 ? withAlpha(up, 0.55) : withAlpha(down, 0.55);
          const y = yM(h);
          ctx.fillRect(xOfIndex(i) - hw / 2, Math.min(y, midY), hw, Math.max(1, Math.abs(y - midY)));
        }
        const plotOsc = (arr: (number | null)[], col: string) => {
          ctx.strokeStyle = col;
          ctx.lineWidth = 1.4;
          ctx.beginPath();
          let s = false;
          for (let i = from; i <= to; i++) {
            const v = arr[i];
            if (v === null || v === undefined) continue;
            const x = xOfIndex(i);
            const y = yM(v);
            if (!s) {
              ctx.moveTo(x, y);
              s = true;
            } else ctx.lineTo(x, y);
          }
          ctx.stroke();
        };
        plotOsc(macd.line, c.series.macdLine);
        plotOsc(macd.signal, c.series.macdSignal);
        ctx.fillStyle = c.series.macdLine;
        ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
        ctx.fillText(ownName(settings, "macd"), rect.x + 6, paneTop + 12);
      } else if (seenOsc === "atr" && atr) {
        let hiA = 1e-6;
        let loA = Infinity;
        for (let i = from; i <= to; i++) {
          const v = atr[i];
          if (v === null || v === undefined) continue;
          if (v > hiA) hiA = v;
          if (v < loA) loA = v;
        }
        if (!Number.isFinite(loA)) loA = 0;
        const spanA = Math.max(1e-6, hiA - loA);
        const yA = (v: number) => paneTop + 14 + ((hiA - v) / spanA) * (rect.h - 22);
        ctx.strokeStyle = c.series.atr;
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        let s = false;
        for (let i = from; i <= to; i++) {
          const v = atr[i];
          if (v === null || v === undefined) continue;
          const x = xOfIndex(i);
          const y = yA(v);
          if (!s) {
            ctx.moveTo(x, y);
            s = true;
          } else ctx.lineTo(x, y);
        }
        ctx.stroke();
        ctx.fillStyle = c.series.atr;
        ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
        const atrNow = newest(atr);
        ctx.fillText(`${ownName(settings, "atr")} ${atrNow !== null ? fmtPrice(atrNow) : "—"}`, rect.x + 6, paneTop + 12);
      }
      ctx.restore();
      if (seenOsc === "rsi") {
        ctx.fillStyle = text;
        ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
        drawPaneFigure(ctx, rect, "70", paneTop + 12 + 0.3 * (rect.h - 20) + 3);
        drawPaneFigure(ctx, rect, "30", paneTop + 12 + 0.7 * (rect.h - 20) + 3);
      }
      ctx.restore();
    };

    const pineSubPanes: PineVisualOverlay[] = [];
    for (const ov of pineOverlays) {
      if (!ov.overlay) {
        pineSubPanes.push(ov);
        continue;
      }
      for (const bc of ov.barcolors ?? []) {
        const x = xOfTime(bc.time);
        if (x < -barW || x > plotW + barW) continue;
        const barIdx = activeBars.findIndex((b) => b.time === bc.time);
        if (barIdx >= 0) {
          const b = activeBars[barIdx]!;
          const yO = priceToY(b.open, minP, maxP, plotH, scaleMode);
          const yC = priceToY(b.close, minP, maxP, plotH, scaleMode);
          const bodyW = Math.max(2, Math.min(20, barW * 0.68));
          ctx.fillStyle = bc.color;
          ctx.fillRect(x - bodyW / 2, Math.min(yO, yC), bodyW, Math.max(1.5, Math.abs(yC - yO)));
        }
      }
      for (const hl of ov.hlines ?? []) {
        const y = priceToY(hl.price, minP, maxP, plotH, scaleMode);
        ctx.strokeStyle = hl.color ?? c.series.pinePlot;
        ctx.setLineDash([5, 5]);
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(plotW, y);
        ctx.stroke();
        ctx.setLineDash([]);
      }
      for (const pl of ov.plots ?? []) {
        if (pl.overlay === false || !pl.points.length) continue;
        ctx.strokeStyle = pl.color ?? c.series.pinePlot;
        ctx.lineWidth = pl.width ?? 1.8;
        ctx.beginPath();
        let started = false;
        for (const [t, v] of pl.points) {
          if (!Number.isFinite(v)) {
            started = false;
            continue;
          }
          const x = xOfTime(t);
          const y = priceToY(v, minP, maxP, plotH, scaleMode);
          if (!started) {
            ctx.moveTo(x, y);
            started = true;
          } else ctx.lineTo(x, y);
        }
        ctx.stroke();
      }
      for (const ln of ov.lines ?? []) {
        ctx.strokeStyle = ln.color ?? c.series.pineLine;
        ctx.lineWidth = Math.max(1, Math.min(5, ln.width ?? 1.5));
        ctx.beginPath();
        ctx.moveTo(xOfTime(ln.t1), priceToY(ln.p1, minP, maxP, plotH, scaleMode));
        ctx.lineTo(xOfTime(ln.t2), priceToY(ln.p2, minP, maxP, plotH, scaleMode));
        ctx.stroke();
      }
      for (const bx of ov.boxes ?? []) {
        const x1 = xOfTime(bx.t1);
        const x2 = xOfTime(bx.t2);
        const y1 = priceToY(bx.top, minP, maxP, plotH, scaleMode);
        const y2 = priceToY(bx.bottom, minP, maxP, plotH, scaleMode);
        const lx = Math.min(x1, x2);
        const ty = Math.min(y1, y2);
        const w = Math.max(2, Math.abs(x2 - x1));
        const h = Math.max(2, Math.abs(y2 - y1));
        if (bx.bg_color) {
          ctx.fillStyle = bx.bg_color;
          ctx.fillRect(lx, ty, w, h);
        }
        ctx.strokeStyle = bx.border_color ?? c.series.pinePlot;
        ctx.lineWidth = 1.2;
        ctx.strokeRect(lx, ty, w, h);
        if (bx.text) {
          ctx.fillStyle = bx.border_color ?? c.text;
          ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
          ctx.fillText(bx.text, lx + 4, ty + 12);
        }
      }
      for (const sh of ov.shapes ?? []) {
        const x = xOfTime(sh.time);
        const y = priceToY(sh.price, minP, maxP, plotH, scaleMode);
        const isUp = sh.shape.toLowerCase().includes("up") || sh.location.toLowerCase().includes("below");
        ctx.fillStyle = sh.color ?? (isUp ? up : down);
        ctx.beginPath();
        const r = 6;
        const dir = isUp ? -1 : 1;
        ctx.moveTo(x, y + dir * r);
        ctx.lineTo(x - r, y - dir * r);
        ctx.lineTo(x + r, y - dir * r);
        ctx.closePath();
        ctx.fill();
        if (sh.text) {
          ctx.font = "bold 10px ui-monospace, SFMono-Regular, Menlo, monospace";
          ctx.fillText(sh.text, x - ctx.measureText(sh.text).width / 2, isUp ? y + r * 2.5 : y - r * 1.6);
        }
      }
      for (const lb of ov.labels ?? []) {
        const x = xOfTime(lb.time);
        const y = priceToY(lb.price, minP, maxP, plotH, scaleMode);
        ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
        const tw = ctx.measureText(lb.text).width + 10;
        ctx.fillStyle = lb.color ?? c.series.pineLine;
        ctx.fillRect(x - tw / 2, y - 16, tw, 15);
        ctx.fillStyle = c.onLastPrice;
        ctx.fillText(lb.text, x - tw / 2 + 5, y - 5);
      }
    }

    // Dedicated lower sub-pane for non-overlay custom Pine indicators (overlay=false, e.g. RSI/MACD/oscillators)
    if (pineSubPanes.length > 0 && plotH >= 140) {
      const own = Math.max(64, Math.min(156, Math.round(plotH * 0.24)));
      const rect: PaneRect = pinePaneBox
        ? { ...boxRect(pinePaneBox), boxed: true }
        : { x: 0, y: plotH - own, w: plotW, h: own, boxed: false };
      const paneH = rect.h;
      const paneTop = rect.y;
      const [fromT, toT] = [activeBars[Math.max(0, Math.floor(indexOfX(rect.x)) - 1)]?.time ?? -Infinity, activeBars[Math.min(activeBars.length - 1, Math.ceil(indexOfX(rect.x + rect.w)))]?.time ?? Infinity];
      ctx.save();
      if (rect.boxed) drawPaneBack(ctx, rect, axisW, c);
      else {
        ctx.fillStyle = withAlpha(c.background, 0.93);
        ctx.fillRect(0, paneTop, plotW, paneH);
        ctx.strokeStyle = c.grid;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(0, paneTop);
        ctx.lineTo(plotW, paneTop);
        ctx.stroke();
      }
      ctx.beginPath();
      ctx.rect(rect.x, rect.y, rect.w, rect.h);
      ctx.clip();

      let loV = Infinity;
      let hiV = -Infinity;
      for (const ov of pineSubPanes) {
        for (const hl of ov.hlines ?? []) {
          if (Number.isFinite(hl.price)) {
            loV = Math.min(loV, hl.price);
            hiV = Math.max(hiV, hl.price);
          }
        }
        for (const pl of ov.plots ?? []) {
          for (const [t, v] of pl.points) {
            // In a box, the scale fits the candles inside it.
            if (Number.isFinite(v) && (!rect.boxed || (t >= fromT && t <= toT))) {
              loV = Math.min(loV, v);
              hiV = Math.max(hiV, v);
            }
          }
        }
      }
      if (!Number.isFinite(loV) || !Number.isFinite(hiV)) {
        loV = 0;
        hiV = 100;
      }
      if (Math.abs(hiV - loV) < 1e-6) {
        loV -= 1;
        hiV += 1;
      }
      const padV = (hiV - loV) * 0.08;
      loV -= padV;
      hiV += padV;
      const ySub = (v: number) => paneTop + paneH - 8 - ((v - loV) / (hiV - loV)) * (paneH - 22);
      const zeroY = ySub(0);

      for (const ov of pineSubPanes) {
        for (const hl of ov.hlines ?? []) {
          const y = ySub(hl.price);
          ctx.strokeStyle = hl.color ?? withAlpha(c.series.neutral, 0.45);
          ctx.setLineDash([4, 4]);
          ctx.beginPath();
          ctx.moveTo(rect.x, y);
          ctx.lineTo(rect.x + rect.w, y);
          ctx.stroke();
          ctx.setLineDash([]);
        }
        for (const pl of ov.plots ?? []) {
          const isHist = pl.style === "histogram" || pl.style === "columns";
          if (isHist) {
            const bw = Math.max(1.5, Math.min(14, barW * 0.6));
            for (const [t, v] of pl.points) {
              if (!Number.isFinite(v)) continue;
              const x = xOfTime(t);
              const y = ySub(v);
              ctx.fillStyle = v >= 0 ? withAlpha(up, 0.7) : withAlpha(down, 0.7);
              ctx.fillRect(x - bw / 2, Math.min(y, zeroY), bw, Math.max(1, Math.abs(zeroY - y)));
            }
          } else {
            ctx.strokeStyle = pl.color ?? c.series.pineSubPlot;
            ctx.lineWidth = pl.width ?? 1.8;
            ctx.beginPath();
            let started = false;
            for (const [t, v] of pl.points) {
              if (!Number.isFinite(v)) {
                started = false;
                continue;
              }
              const x = xOfTime(t);
              const y = ySub(v);
              if (!started) {
                ctx.moveTo(x, y);
                started = true;
              } else ctx.lineTo(x, y);
            }
            ctx.stroke();
          }
        }
      }
      ctx.font = "bold 10px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.fillStyle = accent;
      ctx.fillText(pineSubPanes.map((o) => o.title).join(" · "), rect.x + 8, paneTop + 13);
      ctx.restore();
    }
    for (const p of lowerPanes) {
      const box = studyBoxes[p.key];
      if (box) drawLower(p, { ...boxRect(box), boxed: true });
    }

    // Drawings
    for (const d of shownDrawings) {
      const pts = d.points.map((p) => ({
        x: drawingGeometry.xOfTime(p.time),
        y: priceToY(p.price, minP, maxP, plotH, scaleMode),
        raw: p,
      }));
      const [p0, p1, p2] = pts;
      ctx.strokeStyle = d.color;
      ctx.lineWidth = d.id === selectedId ? 2.8 : 1.8;
      if (drawTool(ctx, d, { ...drawingGeometry, fmtPrice, withAlpha })) continue;
      if (d.tool === "hline" && p0) {
        ctx.beginPath();
        ctx.moveTo(0, p0.y);
        ctx.lineTo(plotW, p0.y);
        ctx.stroke();
      } else if (d.tool === "trend_line" && p0 && p1) {
        ctx.beginPath();
        ctx.moveTo(p0.x, p0.y);
        ctx.lineTo(p1.x, p1.y);
        ctx.stroke();
      } else if (d.tool === "ray" && p0 && p1) {
        const dx = p1.x - p0.x;
        const slope = Math.abs(dx) > 1e-3 ? (p1.y - p0.y) / dx : 0;
        const xe = dx >= 0 ? plotW : 0;
        ctx.beginPath();
        ctx.moveTo(p0.x, p0.y);
        ctx.lineTo(xe, p0.y + slope * (xe - p0.x));
        ctx.stroke();
      } else if (d.tool === "rect" && p0 && p1) {
        const l = Math.min(p0.x, p1.x);
        const t = Math.min(p0.y, p1.y);
        const w = Math.abs(p1.x - p0.x);
        const h = Math.abs(p1.y - p0.y);
        ctx.fillStyle = withAlpha(accent, 0.14);
        ctx.fillRect(l, t, w, h);
        ctx.strokeRect(l, t, w, h);
      } else if (d.tool === "fib" && p0 && p1) {
        const l = Math.min(p0.x, p1.x);
        const r = Math.max(p0.x, p1.x);
        const pr0 = p0.raw.price;
        const pr1 = p1.raw.price;
        for (const f of FIB_LEVELS) {
          const pr = pr0 + (pr1 - pr0) * f;
          const y = priceToY(pr, minP, maxP, plotH, scaleMode);
          ctx.beginPath();
          ctx.moveTo(l, y);
          ctx.lineTo(r, y);
          ctx.stroke();
          ctx.fillStyle = d.color;
          ctx.fillText(`${f.toFixed(3)} (${fmtPrice(pr)})`, l + 4, y - 3);
        }
      } else if ((d.tool === "long_position" || d.tool === "short_position") && p0 && p1 && p2) {
        const isLong = d.tool === "long_position";
        const xL = p0.x;
        const xR = Math.max(xL + 130, p1.x, p2.x);
        const yE = p0.y;
        const yS = p1.y;
        const yT = p2.y;
        ctx.fillStyle = withAlpha(up, 0.22);
        ctx.fillRect(xL, Math.min(yE, yT), xR - xL, Math.max(2, Math.abs(yT - yE)));
        ctx.fillStyle = withAlpha(down, 0.22);
        ctx.fillRect(xL, Math.min(yE, yS), xR - xL, Math.max(2, Math.abs(yS - yE)));
        const rr = computeRiskReward(isLong, p0.raw.price, p1.raw.price, p2.raw.price);
        ctx.fillStyle = c.levelPill;
        ctx.fillRect(xL, yE - 10, 198, 20);
        ctx.fillStyle = c.levelPillText;
        ctx.fillText(`${isLong ? "LONG" : "SHORT"} R:R ${rr.rrRatio.toFixed(2)}`, xL + 6, yE + 4);
      } else if (d.tool === "measure" && p0 && p1) {
        const l = Math.min(p0.x, p1.x);
        const t = Math.min(p0.y, p1.y);
        const w = Math.abs(p1.x - p0.x);
        const h = Math.abs(p1.y - p0.y);
        const diff = p1.raw.price - p0.raw.price;
        const pct = p0.raw.price ? (diff / p0.raw.price) * 100 : 0;
        ctx.fillStyle = diff >= 0 ? withAlpha(up, 0.16) : withAlpha(down, 0.16);
        ctx.fillRect(l, t, w, h);
        ctx.strokeStyle = diff >= 0 ? up : down;
        ctx.strokeRect(l, t, w, h);
        ctx.fillStyle = diff >= 0 ? up : down;
        ctx.fillText(`${diff >= 0 ? "+" : ""}${fmtPrice(diff)} (${pct.toFixed(2)}%)`, l + 4, t - 4);
      }
    }

    drawLineSeries(compare?.values ?? null, c.series.ema50, 1.8);

    if (useGpu && gpu) {
      gpu.render(width, height, dpr, bg, gpuBatch, gpuLineBatch, { plotW, plotH });
    }

    const marked = shownDrawings.find((d) => d.id === selectedId);
    if (marked) {
      ctx.lineWidth = 1.5;
      for (const p of drawingPixels(marked, drawingGeometry)) {
        ctx.fillStyle = marked.color;
        ctx.beginPath();
        ctx.arc(p.x, p.y, 5, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    for (const pt of pendingPts) {
      const px = xOfTime(pt.time);
      const py = priceToY(pt.price, minP, maxP, plotH, scaleMode);
      ctx.fillStyle = accent;
      ctx.beginPath();
      ctx.arc(px, py, 4.5, 0, Math.PI * 2);
      ctx.fill();
    }

    if (lastPrice > 0 && lastBadgeY >= 0 && lastBadgeY <= plotH) {
      // One colour whichever way the bar closed, as on Android.
      ctx.save();
      ctx.strokeStyle = c.lastPrice;
      ctx.setLineDash([6, 6]);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(0, lastBadgeY);
      ctx.lineTo(plotW, lastBadgeY);
      ctx.stroke();
      ctx.restore();
    }

    // Live Bid / Ask spread lines when MT5 is streaming
    if (show.quotes && liveQuote && liveQuote.bid > 0 && liveQuote.ask > 0) {
      const bidY = priceToY(liveQuote.bid, minP, maxP, plotH, scaleMode);
      const askY = priceToY(liveQuote.ask, minP, maxP, plotH, scaleMode);
      ctx.save();
      ctx.setLineDash([2, 4]);
      ctx.lineWidth = 1;
      if (askY >= 0 && askY <= plotH) {
        ctx.strokeStyle = withAlpha(down, 0.55);
        ctx.beginPath();
        ctx.moveTo(0, askY);
        ctx.lineTo(plotW, askY);
        ctx.stroke();
      }
      if (bidY >= 0 && bidY <= plotH) {
        ctx.strokeStyle = withAlpha(up, 0.55);
        ctx.beginPath();
        ctx.moveTo(0, bidY);
        ctx.lineTo(plotW, bidY);
        ctx.stroke();
      }
      ctx.restore();
    }

    // Price alerts: a dotted line with its name clear of the legend and the trade tags.
    if (shownAlerts.length > 0) {
      ctx.save();
      ctx.font = "bold 10px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.lineWidth = 1;
      for (const a of shownAlerts) {
        const price = dragAlert?.id === a.id ? dragAlert.price : a.price;
        const y = priceToY(price, minP, maxP, plotH, scaleMode);
        if (y < 0 || y > plotH) continue;
        ctx.globalAlpha = a.paused ? 0.6 : 1;
        ctx.strokeStyle = text;
        ctx.setLineDash([1, 4]);
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(plotW, y);
        ctx.stroke();
        const words = `${a.paused ? "Alert, paused" : "Alert"} ${fmtPrice(price)}${onMoveAlert ? " ↕" : ""}`;
        const top = Math.max(0, Math.min(plotH - 16, y - 16));
        ctx.fillStyle = axisBg;
        ctx.fillRect(plotW * 0.4, top, ctx.measureText(words).width + 10, 15);
        ctx.fillStyle = text;
        ctx.fillText(words, plotW * 0.4 + 5, top + 11);
      }
      ctx.restore();
    }

    // Live MT5 position and pending order lines (entry / SL / TP), drag preview and trade tags
    tagHitsRef.current = [];
    if (shownTrades.length > 0) {
      ctx.save();
      const tagFont = "bold 10px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.font = tagFont;
      const tagH = 16;
      const closeW = 16;
      const tpNames = targetLabels(shownTrades);
      type Tag = { y: number; text: string; fill: string; ticket: number; closable: boolean; flag: boolean; lineCol: string };
      const tags: Tag[] = [];
      const drawLevelLine = (y: number, col: string, dash: number[], width: number) => {
        ctx.strokeStyle = col;
        ctx.setLineDash(dash);
        ctx.lineWidth = width;
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(plotW, y);
        ctx.stroke();
      };
      for (const tr of shownTrades) {
        const entryY = priceToY(tr.entry, minP, maxP, plotH, scaleMode);
        const entryCol = tr.side === "buy" ? up : down;
        if (entryY >= 0 && entryY <= plotH) {
          drawLevelLine(entryY, entryCol, tr.isPending ? [6, 4] : [], 1.4);
          tags.push(
            tr.isPending
              ? { y: entryY, text: pendingTagText(tr.kind, tr.side, tr.volume), fill: entryCol, ticket: tr.ticket, closable: !!onCloseTrade, flag: true, lineCol: entryCol }
              : {
                  y: entryY,
                  text: positionTagText(tr.side, tr.volume, tr.pnl, accountCurrency),
                  fill: tr.pnl >= 0 ? up : down,
                  ticket: tr.ticket,
                  closable: !!onCloseTrade,
                  flag: false,
                  lineCol: entryCol,
                },
          );
        }
        for (const role of ["sl", "tp"] as const) {
          const dragging = dragTradePreview?.ticket === tr.ticket && dragTradePreview.role === role;
          const level = dragging ? dragTradePreview.price : tr[role];
          if (!(level > 0)) continue;
          const y = priceToY(level, minP, maxP, plotH, scaleMode);
          if (y < 0 || y > plotH) continue;
          const col = role === "sl" ? down : up;
          drawLevelLine(y, col, [5, 3], dragging ? 2.2 : 1.3);
          const label = role === "sl" ? "SL" : (tpNames.get(tr.ticket) ?? "TP");
          const money = moneyAtLevel(tr.side, tr.entry, level, tr.volume, tr.tickSize, tr.tickValue);
          const text = `${levelTagText(label, money, accountCurrency)}${dragging ? ` ${fmtPrice(level)}` : ""} ↕`;
          tags.push({ y, text, fill: col, ticket: tr.ticket, closable: false, flag: false, lineCol: col });
        }
      }
      const placed = stackTags(tags.map((t) => ({ y: t.y, h: tagH })), plotH);
      ctx.setLineDash([]);
      tags.forEach((t, i) => {
        const cy = placed[i]!;
        const textW = ctx.measureText(t.text).width;
        const w = textW + 12 + (t.closable ? closeW : 0) + (t.flag ? 6 : 0);
        const x = plotW - w - 6;
        const top = cy - tagH / 2;
        if (Math.abs(cy - t.y) > 1) {
          // Moved off its line to stay clear of another tag: a short leader shows whose it is.
          ctx.strokeStyle = t.lineCol;
          ctx.lineWidth = 1;
          ctx.beginPath();
          ctx.moveTo(x - 8, t.y);
          ctx.lineTo(x, cy);
          ctx.stroke();
        }
        ctx.fillStyle = t.fill;
        if (t.flag) {
          // Pending order: a flag with a notch on its left edge.
          ctx.beginPath();
          ctx.moveTo(x, top);
          ctx.lineTo(x + w, top);
          ctx.lineTo(x + w, top + tagH);
          ctx.lineTo(x, top + tagH);
          ctx.lineTo(x + 6, cy);
          ctx.closePath();
          ctx.fill();
        } else {
          ctx.fillRect(x, top, w, tagH);
        }
        ctx.fillStyle = c.onDirection;
        ctx.fillText(t.text, x + 6 + (t.flag ? 6 : 0), cy + 3.5);
        if (t.closable) {
          const bx = x + w - closeW;
          ctx.strokeStyle = c.onDirection;
          ctx.globalAlpha = 0.5;
          ctx.beginPath();
          ctx.moveTo(bx, top + 2);
          ctx.lineTo(bx, top + tagH - 2);
          ctx.stroke();
          ctx.globalAlpha = 1;
          ctx.fillText("×", bx + 5, cy + 3.5);
          tagHitsRef.current.push({ ticket: t.ticket, x: bx, y: top, w: closeW, h: tagH });
        }
      });
      ctx.restore();
    }

    if (cross) {
      ctx.save();
      ctx.strokeStyle = c.crosshair;
      ctx.setLineDash([4, 4]);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(cross.x, 0);
      ctx.lineTo(cross.x, plotH);
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(0, cross.y);
      ctx.lineTo(plotW, cross.y);
      ctx.stroke();
      if (magnetSnap) {
        ctx.setLineDash([]);
        ctx.strokeStyle = accent;
        ctx.lineWidth = 1.8;
        ctx.beginPath();
        ctx.arc(magnetSnap.x, magnetSnap.y, 5.5, 0, Math.PI * 2);
        ctx.stroke();
      }
      ctx.restore();
    } else if (syncedTimeSec !== null && syncedTimeSec !== undefined && activeBars.length > 0) {
      const sx = xOfTime(syncedTimeSec);
      if (sx >= 0 && sx <= plotW) {
        ctx.save();
        ctx.strokeStyle = withAlpha(accent, 0.72);
        ctx.setLineDash([3, 3]);
        ctx.lineWidth = 1.2;
        ctx.beginPath();
        ctx.moveTo(sx, 0);
        ctx.lineTo(sx, plotH);
        ctx.stroke();
        ctx.restore();
      }
    }

    ctx.restore();

    // Right-axis Last-Price Badge
    if (lastPrice > 0 && lastBadgeY >= 0 && lastBadgeY <= plotH) {
      // Android's tag: the axis strip's full width, sized from the type.
      const line = AXIS_FONT_PX * 1.15;
      ctx.fillStyle = c.lastPrice;
      ctx.fillRect(plotW, lastBadgeY - line * 0.75, axisW, line * (countdown ? 2.25 : 1.25));
      ctx.fillStyle = c.onLastPrice;
      ctx.font = `bold ${AXIS_FONT_PX}px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText(fmtPrice(lastPrice), plotW + 5, lastBadgeY + AXIS_FONT_PX * 0.36);
      if (countdown) {
        ctx.font = `${AXIS_FONT_PX}px ui-monospace, SFMono-Regular, Menlo, monospace`;
        ctx.fillText(countdown, plotW + 5, lastBadgeY + line + AXIS_FONT_PX * 0.36);
      }
    }

    // Crosshair price pill on right axis
    if (cross) {
      const cp = magnetSnap ? magnetSnap.price : yToPrice(cross.y, minP, maxP, plotH, scaleMode);
      const tagH = AXIS_FONT_PX * 1.4;
      ctx.fillStyle = withAlpha(c.crosshair, 0.9);
      ctx.fillRect(plotW, cross.y - tagH / 2, axisW, tagH);
      ctx.fillStyle = c.onCrosshair;
      ctx.font = "10.5px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.fillText(formatScaleLabel(cp, basePrice, scaleMode, fmtPrice(cp)), plotW + 5, cross.y + 3.5);
    }

    // Lower studies in panes of their own
    ownPanes.slice(0, shownPanes).forEach((p, n) => {
      drawLower(p, { x: 0, y: plotH + n * oscEach, w: plotW, h: oscEach, boxed: false });
    });

    // Time Axis (bottom strip)
    const timeTop = plotH + oscH;
    ctx.strokeStyle = axisBorder;
    ctx.beginPath();
    ctx.moveTo(0, timeTop);
    ctx.lineTo(width, timeTop);
    ctx.stroke();

    const crossTimeX = cross ? cross.x : -999;
    ctx.fillStyle = text;
    ctx.font = "10.5px ui-monospace, SFMono-Regular, Menlo, monospace";
    for (const t of timeTicks) {
      if (Math.abs(t.x - crossTimeX) < 42) continue;
      ctx.fillText(t.label, t.x - ctx.measureText(t.label).width / 2, timeTop + 16);
    }

    // Crosshair time pill on bottom axis
    if (cross) {
      const idx = Math.max(0, Math.min(activeBars.length - 1, Math.floor(indexOfX(cross.x))));
      const b = activeBars[idx];
      if (b) {
        const lbl = fmtTimeLabel(b.time, timeframe);
        const tw = ctx.measureText(lbl).width + 10;
        const bx = Math.max(2, Math.min(plotW - tw - 2, cross.x - tw / 2));
        ctx.fillStyle = withAlpha(c.crosshair, 0.9);
        ctx.fillRect(bx, timeTop + 2, tw, timeH - 4);
        ctx.fillStyle = c.onCrosshair;
        ctx.fillText(lbl, bx + 5, timeTop + 16);
      }
    }
  }, [
    likely,
    activeBars,
    width,
    height,
    axisW,
    plotW,
    plotH,
    oscH,
    seenOsc,
    oscEach,
    shownPanes,
    priceStudies,
    minP,
    maxP,
    style,
    scaleMode,
    colours,
    pineOverlays,
    shownDrawings,
    pendingPts,
    crosshair,
    visStart,
    visEnd,
    barW,
    firstVisible,
    seenVolume,
    volumeBox,
    studyBoxes,
    lowerPanes,
    pinePaneBox,
    timeframe,
    ema20,
    ema50,
    ema200,
    sma20,
    bb,
    vwap,
    supertrend,
    sessionLevels,
    rsi,
    macd,
    atr,
    xOfIndex,
    indexOfX,
    xOfTime,
    liveQuote,
    shownTrades,
    dragTradePreview,
    onCloseTrade,
    accountCurrency,
    priceDigits,
    fmtPrice,
    replayActive,
    barSeconds,
    countdown,
    drawingGeometry,
    selectedId,
    compare,
    gpuActive,
    magnetSnap,
    syncedTimeSec,
    show,
    shownAlerts,
    dragAlert,
    onMoveAlert,
  ]);

  const latestBar = activeBars[activeBars.length - 1];
  const prevBar = activeBars[activeBars.length - 2];
  const lastClose = latestBar?.close ?? 0;
  const chgPct =
    latestBar && prevBar && prevBar.close > 0
      ? ((latestBar.close - prevBar.close) / prevBar.close) * 100
      : latestBar && latestBar.open > 0
        ? ((latestBar.close - latestBar.open) / latestBar.open) * 100
        : 0;

  const hudIndex = useMemo(() => {
    if (!crosshair || activeBars.length === 0) return activeBars.length - 1;
    return Math.max(0, Math.min(activeBars.length - 1, Math.floor(indexOfX(crosshair.x))));
  }, [crosshair, activeBars.length, indexOfX]);
  const hudBar = activeBars[hudIndex] ?? latestBar;
  const floatingPnl = paperPos ? (paperPos.buy ? lastClose - paperPos.entry : paperPos.entry - lastClose) : 0;

  useEffect(() => {
    if (!onCrosshairTimeChange) return;
    if (!crosshair || crosshair.x > plotW || crosshair.y > plotH || activeBars.length === 0) {
      onCrosshairTimeChange(null);
      return;
    }
    const idx = Math.max(0, Math.min(activeBars.length - 1, Math.floor(indexOfX(crosshair.x))));
    onCrosshairTimeChange(activeBars[idx]?.time ?? null);
  }, [crosshair, plotW, plotH, activeBars, indexOfX, onCrosshairTimeChange]);

  function zoneAt(x: number, y: number): "plot" | "y-axis" | "x-axis" {
    if (x >= plotW && y < plotH + oscH) return "y-axis";
    if (y >= plotH + oscH && x < plotW) return "x-axis";
    return "plot";
  }

  function zoomY(factor: number, baseMin = minP, baseMax = maxP) {
    const mid = (baseMin + baseMax) / 2;
    const half = Math.max(1e-6, ((baseMax - baseMin) / 2) * factor);
    setAutoScaleY(false);
    setManualY({ min: mid - half, max: mid + half });
  }

  function resetAxes() {
    setAutoScaleY(true);
    setManualY(null);
    setBarsVisible(80);
    setRightOffset(4);
  }

  function pushDrawing(next: ChartDrawing) {
    setUndoStack((u) => [...u.slice(-49), drawings]);
    setRedoStack([]);
    setDrawings((d) => [...d, next]);
  }

  function finishDrawing(points: ChartDrawing["points"]) {
    const id = `d-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    pushDrawing({ id, tool: tool as Exclude<DrawingTool, "move">, points, color: colours.lastPrice });
    setPendingPts([]);
    setTool("move");
    setSelectedId(id);
    setShow((v) => (v.drawings ? v : { ...v, drawings: true }));
  }

  function deleteDrawing(id: string) {
    setUndoStack((u) => [...u.slice(-49), drawings]);
    setRedoStack([]);
    setDrawings((all) => all.filter((d) => d.id !== id));
    setSelectedId(null);
  }

  const changeDrawing = (next: ChartDrawing) =>
    setDrawings((all) => all.map((d) => (d.id === next.id ? next : d)));

  /** Drags the selected drawing, or one of its points, to the pointer. */
  function dragDrawing(
    drag: { from: ChartDrawing; point: number; startX: number; startY: number },
    x: number,
    y: number,
    modifierHeld = false,
  ) {
    const grabbed = drag.from.points[drag.point];
    if (grabbed) {
      const mode = effectiveMagnetMode(magnetMode, modifierHeld);
      const snap = snapToBarOhlc({
        x,
        y,
        bars: activeBars,
        indexOfX,
        minP,
        maxP,
        plotH,
        scaleMode,
        mode,
      });
      const idx = snap.barIndex >= 0 ? snap.barIndex : Math.max(0, Math.min(activeBars.length - 1, Math.floor(indexOfX(x))));
      const time = activeBars[idx]?.time ?? grabbed.time;
      changeDrawing({ ...drag.from, points: drag.from.points.map((p) => (p === grabbed ? { time, price: snap.price } : p)) });
      return;
    }
    const byY = y - drag.startY;
    changeDrawing(
      moveDrawing(drag.from, activeBars, barSeconds, Math.round((x - drag.startX) / barW), (price) =>
        yToPrice(priceToY(price, minP, maxP, plotH, scaleMode) + byY, minP, maxP, plotH, scaleMode),
      ),
    );
  }

  function placePointAt(x: number, y: number, modifierHeld = false) {
    if (x > plotW || y > plotH) return;
    const mode = effectiveMagnetMode(magnetMode, modifierHeld);
    const snap = snapToBarOhlc({
      x,
      y,
      bars: activeBars,
      indexOfX,
      minP,
      maxP,
      plotH,
      scaleMode,
      mode,
    });
    const idx = snap.barIndex >= 0 ? snap.barIndex : Math.max(0, Math.min(activeBars.length - 1, Math.floor(indexOfX(x))));
    const t = activeBars[idx]?.time ?? Math.floor(Date.now() / 1000);
    const nextPts = [...pendingPts, { time: t, price: snap.price }];
    const spec = TOOLS.find((item) => item.id === tool);
    if (spec && nextPts.length >= spec.pts) {
      finishDrawing(nextPts);
    } else {
      setPendingPts(nextPts);
    }
  }

  const toggleOverlay = (k: keyof OverlayFlags) => {
    unhide(k);
    setOverlays((o) => ({ ...o, [k]: !o[k] }));
  };
  const toggleDrawer = (k: DrawerKind) => setDrawer((d) => (d === k ? "none" : k));

  const activeToolSpec = TOOLS.find((t) => t.id === tool);
  const filteredSymbols = useMemo(() => {
    const q = marketFilter.trim().toLowerCase();
    if (!q) return symbols;
    return symbols.filter(
      (s) => s.toLowerCase().includes(q) || marketName(s).toLowerCase().includes(q),
    );
  }, [symbols, marketFilter]);

  const flip = (kind: Shown) => setShow((v) => ({ ...v, [kind]: !v[kind] }));
  const valueAt = (values: readonly (number | null)[] | null | undefined) => {
    const v = values?.[hudIndex];
    return v === null || v === undefined ? undefined : fmtPrice(v);
  };
  const overlayValue: Partial<Record<keyof OverlayFlags, string | undefined>> = {
    ema20: valueAt(ema20), ema50: valueAt(ema50), ema200: valueAt(ema200), sma20: valueAt(sma20),
    bollinger: bb && bb.upper[hudIndex] != null && bb.lower[hudIndex] != null ? `${fmtPrice(bb.upper[hudIndex]!)} / ${fmtPrice(bb.lower[hudIndex]!)}` : undefined,
    vwap: valueAt(vwap),
    supertrend: supertrend?.[hudIndex]?.value != null ? fmtPrice(supertrend[hudIndex]!.value!) : undefined,
  };
  const place = (key: string) => ({ boxed: Boolean(studyBoxes[key]), onPlace: () => (studyBoxes[key] ? placeStudy(key, null) : liftStudy(key, null)) });
  const scriptRow = (id: string, name: string, off: boolean, hide: () => void): LegendRow => {
    const run = scriptRuns[id];
    return {
      key: `script:${id}`, name, script: true, hidden: off, problem: run?.problem, onHide: hide,
      ...(pinePanes.some((o) => o.id === id) ? place("pine") : {}),
      onSettings: onScriptInputs && (() => {
        setSettingsFor(id);
        setDrawer("script");
      }),
      onRemove: onRemovePineScript && (() => {
        unhide(`script:${id}`);
        onRemovePineScript(id);
      }),
    };
  };
  const specOf = (key: string): Record<string, unknown> | undefined => OWN_SPECS[key] ?? studyEngine?.catalogue.find((c) => c.key === key)?.spec;
  const nameOf = (key: string) => (OWN_SPECS[key] ? ownName(settings, key) : (studyEngine?.catalogue.find((c) => c.key === key)?.name ?? key));
  /** The gear, on a study that has something to set. */
  const studySettings = (key: string) => (fieldsOf(specOf(key) ?? {}, settings[key]).length > 0 ? { onSettings: () => { setSettingsFor(key); setSettingRefused(""); setDrawer("study"); } } : {});
  const setOnStudy = (key: string, values: Record<string, unknown>) => {
    const spec = specOf(key) ?? {};
    const field = fieldsOf(spec, settings[key]).find((f) => values[f.name] !== undefined && values[f.name] !== f.value);
    if (!field) return;
    const next = withSetting(settings, key, spec, field.name, values[field.name]);
    if (!next) return setSettingRefused(field.kind === "int" ? `${field.label}: use a whole number from 1 to 500.` : `${field.label}: use a number above 0, up to 100.`);
    if (key === "macd" && ownSpec(next, key).fast! >= ownSpec(next, key).slow!) return setSettingRefused("The fast length has to be shorter than the slow one.");
    const same = ["ema20", "ema50", "ema200"].find((k) => key.startsWith("ema") && k !== key && overlays[k as "ema20"] && ownSpec(next, k).period === ownSpec(next, key).period);
    if (same) return setSettingRefused(`${ownName(next, key)} is on the chart already.`);
    setSettingRefused("");
    setSettings(next);
  };
  const legendRows: LegendRow[] = [
    ...(Object.keys(OVERLAY_WORDS) as (keyof OverlayFlags)[]).filter((k) => overlays[k]).map((k): LegendRow => ({
      key: k, name: OWN_SPECS[k] ? ownName(settings, k) : OVERLAY_WORDS[k][0], ...studySettings(k), tone: OVERLAY_WORDS[k][1], value: overlayValue[k], hidden: hidden.includes(k),
      onHide: () => toggleHidden(k), onRemove: () => toggleOverlay(k),
    })),
    ...(compareSymbol && compareSymbol !== symbol ? [{
      key: "compare", name: `Compare ${compareSymbol}`, tone: "ema50", hidden: hidden.includes("compare"),
      value: typeof compare?.percents[hudIndex] === "number" ? `${compare.percents[hudIndex]! >= 0 ? "+" : "−"}${Math.abs(compare.percents[hudIndex]!).toFixed(2)}%` : undefined,
      problem: compareFailed ? "no prices right now" : undefined,
      onHide: () => toggleHidden("compare"),
      onRemove: () => {
        unhide("compare");
        setCompareSymbol("");
      },
    }] : []),
    ...(volumeDock === "off" ? [] : [{
      key: "volume", name: VOLUME_WORDS[volumeDock], hidden: hidden.includes("volume"),
      onHide: () => toggleHidden("volume"), onSettings: () => setDrawer("indicators"), onRemove: () => pickVolume("off"),
    }]),
    ...(oscPane === "none" ? [] : [{
      key: oscPane as string, name: ownName(settings, oscPane), ...studySettings(oscPane), hidden: hidden.includes(oscPane), ...(hidden.includes(oscPane) ? {} : place(oscPane)),
      onHide: () => toggleHidden(oscPane), onRemove: () => removeStudy(oscPane),
    }]),
    ...studies.filter((k) => k !== oscPane).map((k): LegendRow => ({
      key: k,
      name: studyEngine?.catalogue.find((c) => c.key === k)?.name ?? k,
      hidden: hidden.includes(k),
      problem: failedStudies.includes(k) ? "cannot be drawn on these candles" : undefined,
      ...studySettings(k),
      ...(subStudies.some((d) => d.key === k) ? place(k) : {}),
      onHide: () => toggleHidden(k), onRemove: () => removeStudy(k),
    })),
    ...pineScripts.map((sc) => scriptRow(sc.id, sc.title, !sc.enabled, () => onTogglePineScript?.(sc.id))),
    ...installedScripts.map((sc) => scriptRow(sc.id, sc.title, hidden.includes(`script:${sc.id}`), () => toggleHidden(`script:${sc.id}`))),
  ];
  const legendIsOpen = legendOpen ?? (width >= 700 && !secondary);
  const allHidden = legendRows.length > 0 && legendRows.every((r) => r.hidden);
  const hideAll = () => {
    // Own scripts are switched together: one save, not one each.
    onApplyPineScripts?.(pineScripts.map((sc) => ({ ...sc, enabled: allHidden })));
    const own = new Set(pineScripts.map((sc) => `script:${sc.id}`));
    setHidden(allHidden ? [] : legendRows.map((r) => r.key).filter((k) => !own.has(k)).sort());
  };
  const settingsScript = pineScripts.find((sc) => sc.id === settingsFor);
  const settingsInstalled = installedScripts.find((sc) => sc.id === settingsFor);
  const standard = () => {
    setShow(SHOW_ALL);
    setTradeBar(null);
    setStudyBoxes({});
    setVolumeBox(null);
    setBoxSelected(null);
  };

  const canvasCursorClass =
    tool !== "move" || placing
      ? "is-draw"
      : hoverZone === "y-axis"
        ? "is-y-axis"
        : hoverZone === "x-axis"
          ? "is-x-axis"
          : "is-move";

  return (
    <div className={`uc-terminal${fullscreen ? " is-fullscreen" : ""}`}>
      {/* Slim Top Bar */}
      <div className="uc-topbar">
        <button
          type="button"
          className="uc-sym-btn"
          aria-expanded={drawer === "markets"}
          onClick={() => toggleDrawer("markets")}
        >
          <span>{symbol}</span>
          {latestBar && <span className="uc-sym-price">{fmtPrice(latestBar.close)}</span>}
          {latestBar && (
            <span className={`uc-sym-chg ${chgPct >= 0 ? "is-up" : "is-down"}`}>
              <span aria-hidden="true">{chgPct >= 0 ? "▲ " : "▼ "}</span>
              {chgPct >= 0 ? "+" : "−"}
              {Math.abs(chgPct).toFixed(2)}%
            </span>
          )}
          <span aria-hidden="true">▾</span>
        </button>
        {show.switches && !secondary && orders && <Link to="/settings/accounts" className="uc-account" title="Change account">{orders.account}</Link>}

        {/* Compact Timeframe Picker on Mobile */}
        <select
          className="uc-tf-mobile"
          aria-label="Candle length"
          value={timeframe}
          onChange={(e) => onTimeframeChange?.(e.target.value as Timeframe)}
        >
          {TIMEFRAMES.map((t) => (
            <option key={t.id} value={t.id}>
              {SHORT_TF[t.id]}
            </option>
          ))}
        </select>

        {/* Full Timeframe Strip on Tablet & Desktop */}
        <div className="uc-tf-desktop" role="group" aria-label="Candle length">
          {TIMEFRAMES.map((t) => (
            <button
              key={t.id}
              type="button"
              className="uc-tf-btn"
              aria-pressed={timeframe === t.id}
              title={t.label}
              onClick={() => onTimeframeChange?.(t.id)}
            >
              {SHORT_TF[t.id]}
            </button>
          ))}
        </div>

        {/* Desktop quick shortcuts (also always in bottom dock!) */}
        <span className="uc-sep uc-desktop-only" aria-hidden="true" />
        <select
          className="uc-select uc-desktop-only"
          aria-label="Chart style"
          value={style}
          onChange={(e) => setStyle(e.target.value as ChartStyle)}
        >
          {STYLES.map((s) => (
            <option key={s.id} value={s.id}>
              {s.label}
            </option>
          ))}
        </select>

        {liveLabel && (
          <span className="uc-live-pill" title={`Where these prices come from: ${liveLabel}`}>
            <span className="uc-live-full">● {liveLabel}</span>
            <span className="uc-live-short" aria-hidden="true">● Live</span>
          </span>
        )}

        {onSaveView && (
          <button
            type="button"
            className="uc-chip uc-views-btn"
            aria-pressed={drawer === "views"}
            title="Saved chart views (synced across Web, Android & Desktop)"
            onClick={() => {
              if (!viewNameDraft) setViewNameDraft(`${symbol} ${SHORT_TF[timeframe]}`);
              setDrawer((d) => (d === "views" ? "none" : "views"));
            }}
          >
            {savedViews.find((v) => v.id === activeViewId)?.name ?? "Views"}
            {savedViews.length > 0 && <span className="uc-badge">{savedViews.length}</span>}
          </button>
        )}

        {canOrder && !replayActive && (
          <button type="button" className="uc-chip uc-spacer uc-order-btn" aria-pressed={drawer === "order"} title="Limit or stop order" onClick={() => toggleDrawer("order")}>
            <span className="uc-order-full">Limit or stop order</span>
            <span className="uc-order-short" aria-hidden="true">Order</span>
          </button>
        )}

        <button
          type="button"
          className={`uc-chip${canOrder && !replayActive ? "" : " uc-spacer"}`}
          aria-pressed={fullscreen}
          onClick={() => setFullscreen((v) => !v)}
        >
          {fullscreen ? "Exit" : "Full"}
        </button>
      </div>

      {barPlace === "top" && buySell}
      {/* Main Full-Height Chart Stage */}
      <div className="uc-stage">
        {railOpen && (
          <div className="uc-draw-rail" role="group" aria-label="Drawing tools">
            {TOOLS.map((t) => (
              <button
                key={t.id}
                type="button"
                className="uc-draw-btn"
                title={t.label}
                aria-pressed={tool === t.id}
                onClick={() => {
                  setTool(t.id);
                  setPendingPts([]);
                  setSelectedId(null);
                }}
              >
                {t.short}
              </button>
            ))}
            <button
              type="button"
              className="uc-draw-btn"
              title="OHLC Magnet snap (M to cycle, hold Ctrl/Cmd to toggle)"
              aria-pressed={magnetMode !== "off"}
              onClick={() => setMagnetMode((m) => nextMagnetMode(m))}
            >
              {magnetMode === "off" ? "Magnet: off" : magnetMode === "weak" ? "Magnet: near" : "Magnet: strong"}
            </button>
            <button
              type="button"
              className="uc-draw-btn"
              disabled={undoStack.length === 0}
              onClick={() => {
                const prev = undoStack[undoStack.length - 1];
                if (!prev) return;
                setRedoStack((r) => [...r, drawings]);
                setDrawings(prev);
                setUndoStack((u) => u.slice(0, -1));
              }}
            >
              Undo
            </button>
            <button
              type="button"
              className="uc-draw-btn"
              disabled={redoStack.length === 0}
              onClick={() => {
                const next = redoStack[redoStack.length - 1];
                if (!next) return;
                setUndoStack((u) => [...u, drawings]);
                setDrawings(next);
                setRedoStack((r) => r.slice(0, -1));
              }}
            >
              Redo
            </button>
            {drawings.length > 0 && (
              <button
                type="button"
                className="uc-draw-btn"
                onClick={() => {
                  setUndoStack((u) => [...u, drawings]);
                  setDrawings([]);
                }}
              >
                Clear
              </button>
            )}
          </div>
        )}

        <div ref={wrapRef} className="uc-canvas-wrap">
          {empty && <div className="uc-empty" role="status"><p>{empty.words}</p><button type="button" className="uc-btn" onClick={empty.retry}>Try again</button></div>}
          {/* Compact Live OHLCV + Indicator Legend HUD */}
          <div className="uc-hud">
            <div className="uc-hud-ohlc">
              <span className="uc-hud-sym">
                {symbol} · {SHORT_TF[timeframe]}
              </span>
              {loading && <span>Loading…</span>}
              {hudBar && (
                <>
                  <span>
                    O <span className="uc-hud-val">{fmtPrice(hudBar.open)}</span>
                  </span>
                  <span>
                    H <span className="uc-hud-val">{fmtPrice(hudBar.high)}</span>
                  </span>
                  <span>
                    L <span className="uc-hud-val">{fmtPrice(hudBar.low)}</span>
                  </span>
                  <span>
                    C{" "}
                    <span className={hudBar.close >= hudBar.open ? "uc-hud-up" : "uc-hud-down"}>
                      <span aria-hidden="true">{hudBar.close >= hudBar.open ? "▲ " : "▼ "}</span>
                      {fmtPrice(hudBar.close)}
                    </span>
                  </span>
                </>
              )}
            </div>
            <div className="uc-hud-tags">
              {studies.length > 0 && studiesUnavailable && <span className="uc-hud-tag">Studies could not load. Refresh to try again.</span>}
              {failedStudies.length > 0 && <span className="uc-hud-tag">Cannot draw {failedStudies.join(", ")}</span>}
              {wantedPanes > shownPanes && <span className="uc-hud-tag">{wantedPanes - shownPanes} more below: make the chart taller</span>}
            </div>
            <ChartLegend rows={legendRows} open={legendIsOpen} onOpen={setLegendOpen} onAdd={() => setDrawer("indicators")} />
          </div>

          {placing && (
            <div className="uc-draw-prompt" role="status">
              <span>{placeHint || `Press the price for your ${placing.side} ${placing.kind}`}</span>
              <button type="button" className="uc-chip" onClick={() => { setPlacing(null); setPlaceHint(""); }}>Cancel</button>
            </div>
          )}

          {/* Guided Drawing Placement Prompt */}
          {tool !== "move" && activeToolSpec && (
            <div className="uc-draw-prompt">
              <span>
                {Number.isFinite(activeToolSpec.pts)
                  ? `Tap ${pendingPts.length + 1}/${activeToolSpec.pts} · ${activeToolSpec.label}`
                  : `${activeToolSpec.label} · tap each point`}
              </span>
              {!Number.isFinite(activeToolSpec.pts) && pendingPts.length > 1 && (
                <button type="button" className="uc-chip uc-chip-primary" onClick={() => finishDrawing(pendingPts)}>
                  Done
                </button>
              )}
              <button
                type="button"
                className="uc-chip"
                onClick={() => {
                  setTool("move");
                  setPendingPts([]);
                }}
              >
                Cancel
              </button>
            </div>
          )}

          {tool === "move" && selected && (
            <div className="uc-draw-prompt" role="group" aria-label="Selected drawing">
              {selected.tool === "text" ? (
                <input
                  key={selected.id}
                  className="uc-draw-text"
                  aria-label="Text"
                  placeholder="Text"
                  maxLength={120}
                  autoFocus
                  value={selected.text ?? ""}
                  onChange={(e) => changeDrawing({ ...selected, text: e.target.value })}
                  onKeyDown={(e) => e.key === "Enter" && setSelectedId(null)}
                />
              ) : (
                <span>{TOOLS.find((t) => t.id === selected.tool)?.label}</span>
              )}
              {/^#[0-9a-f]{6}$/i.test(selected.color) && (
                <input
                  type="color"
                  className="uc-draw-colour"
                  aria-label="Colour"
                  value={selected.color}
                  onChange={(e) => changeDrawing({ ...selected, color: e.target.value })}
                />
              )}
              {(selected.tool === "long_position" || selected.tool === "short_position") &&
                selected.points.length === 3 &&
                onPlaceFromBox && (() => {
                  const isLong = selected.tool === "long_position";
                  const [b0, b1, b2] = selected.points;
                  if (!b0 || !b1 || !b2) return null;
                  const rr = computeRiskReward(isLong, b0.price, b1.price, b2.price);
                  return (
                    <button
                      type="button"
                      className="uc-chip uc-chip-primary"
                      onClick={() => onPlaceFromBox(isLong ? "buy" : "sell", rr.entry, rr.stop, rr.target)}
                    >
                      Place {isLong ? "Buy" : "Sell"} ({rr.rrRatio.toFixed(2)}R)
                    </button>
                  );
                })()}
              {onCreateAlertAtPrice &&
                selected.points.length > 0 &&
                ["hline", "hray", "trend_line", "rect", "price_range"].includes(selected.tool) && (
                  <button
                    type="button"
                    className="uc-chip"
                    onClick={() => {
                      const pts = selected.points;
                      const level =
                        pts.length >= 2 && (selected.tool === "rect" || selected.tool === "price_range")
                          ? (pts[0]!.price + pts[1]!.price) * 0.5
                          : pts[pts.length - 1]!.price;
                      onCreateAlertAtPrice(level);
                    }}
                  >
                    Alert @ {fmtPrice(selected.points[selected.points.length - 1]!.price)}
                  </button>
                )}
              <button type="button" className="uc-chip" onClick={() => deleteDrawing(selected.id)}>
                Delete
              </button>
              <button type="button" className="uc-chip" onClick={() => setSelectedId(null)}>
                Done
              </button>
            </div>
          )}

          {/* Drag SL/TP Live Confirmation Overlay */}
          {pendingTradeEdit && onModifyTradeLine && (
            <div className="uc-drag-confirm" role="dialog" aria-label="Confirm trade level change">
              <span>
                Move #{pendingTradeEdit.ticket} {pendingTradeEdit.role.toUpperCase()} →{" "}
                <strong>{fmtPrice(pendingTradeEdit.price)}</strong>
              </span>
              <button
                type="button"
                className="uc-chip uc-chip-primary"
                disabled={tradeBusy}
                onClick={() => {
                  const edit = pendingTradeEdit;
                  setTradeBusy(true);
                  void onModifyTradeLine(edit.ticket, edit.role, edit.price)
                    .finally(() => {
                      setTradeBusy(false);
                      setPendingTradeEdit(null);
                      setDragTradePreview(null);
                    });
                }}
              >
                {tradeBusy ? "Saving…" : "Apply"}
              </button>
              <button
                type="button"
                className="uc-chip"
                disabled={tradeBusy}
                onClick={() => {
                  setPendingTradeEdit(null);
                  setDragTradePreview(null);
                }}
              >
                Cancel
              </button>
            </div>
          )}

          {closingTrade && onCloseTrade && (
            <div className="uc-drag-confirm" role="dialog" aria-label={closingTrade.isPending ? "Cancel pending order" : "Close position"}>
              <span>
                {closingTrade.isPending
                  ? `Cancel pending order #${closingTrade.ticket}: ${pendingTagText(closingTrade.kind, closingTrade.side, closingTrade.volume)} at ${fmtPrice(closingTrade.entry)}`
                  : `Close position #${closingTrade.ticket}: ${positionTagText(closingTrade.side, closingTrade.volume, closingTrade.pnl, accountCurrency)}`}
              </span>
              <button
                type="button"
                className="uc-chip uc-chip-primary"
                disabled={tradeBusy}
                onClick={() => {
                  const ticket = closingTrade.ticket;
                  setTradeBusy(true);
                  void onCloseTrade(ticket).finally(() => {
                    setTradeBusy(false);
                    setClosingTicket(null);
                  });
                }}
              >
                {tradeBusy
                  ? "Sending…"
                  : closingTrade.isPending
                    ? "Cancel this order"
                    : `Close ${formatLots(closingTrade.volume)} lots at market`}
              </button>
              <button type="button" className="uc-chip" disabled={tradeBusy} onClick={() => setClosingTicket(null)}>
                Keep it as it is
              </button>
            </div>
          )}

          {/* Right-Axis `+` Quick Action Button (Alert / Pending Order / H-Line at hovered price) */}
          {crosshair && crosshair.x <= plotW && crosshair.y >= 14 && crosshair.y <= plotH - 14 && !axisMenu && (
            <button
              type="button"
              className="uc-axis-plus"
              style={{ left: `${plotW - 12}px`, top: `${crosshair.y}px` }}
              title="Quick alert, order, or line at this price"
              aria-label="Quick actions at hovered price"
              onClick={() => {
                const cp = magnetSnap ? magnetSnap.price : yToPrice(crosshair.y, minP, maxP, plotH, scaleMode);
                setAxisMenu({ price: cp, y: crosshair.y });
              }}
            >
              +
            </button>
          )}
          {axisMenu && (() => {
            const refPrice = liveQuote && liveQuote.bid > 0 ? liveQuote.bid : lastClose;
            const buyKind: "limit" | "stop" = axisMenu.price <= refPrice ? "limit" : "stop";
            const sellKind: "limit" | "stop" = axisMenu.price >= refPrice ? "limit" : "stop";
            const menuTop = Math.max(8, Math.min(plotH - 150, axisMenu.y - 16));
            return (
              <div
                className="uc-axis-menu"
                role="menu"
                aria-label="Quick actions at price"
                style={{ right: `${axisW + 8}px`, top: `${menuTop}px` }}
              >
                <div className="uc-axis-menu-head">
                  <span>{symbol} @ {fmtPrice(axisMenu.price)}</span>
                  <button type="button" className="uc-pine-act" aria-label="Close" onClick={() => setAxisMenu(null)}>
                    ×
                  </button>
                </div>
                {onCreateAlertAtPrice && (
                  <button
                    type="button"
                    role="menuitem"
                    className="uc-axis-menu-item"
                    onClick={() => {
                      onCreateAlertAtPrice(axisMenu.price);
                      setAxisMenu(null);
                    }}
                  >
                    Set Price Alert @ {fmtPrice(axisMenu.price)}
                  </button>
                )}
                {canOrder && orders && !orders.blocked && !orders.waiting && orders.quote && (
                  <>
                    <button
                      type="button"
                      role="menuitem"
                      className="uc-axis-menu-item is-buy"
                      onClick={() => startOrder("buy", axisMenu.price)}
                    >
                      ▲ Buy {buyKind} at {fmtPrice(axisMenu.price)}
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="uc-axis-menu-item is-sell"
                      onClick={() => startOrder("sell", axisMenu.price)}
                    >
                      ▼ Sell {sellKind} at {fmtPrice(axisMenu.price)}
                    </button>
                  </>
                )}
                <button
                  type="button"
                  role="menuitem"
                  className="uc-axis-menu-item"
                  onClick={() => {
                    const t = activeBars[activeBars.length - 1]?.time ?? Math.floor(Date.now() / 1000);
                    pushDrawing({
                      id: `d-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
                      tool: "hline",
                      points: [{ time: t, price: axisMenu.price }],
                      color: colours.lastPrice,
                    });
                    setAxisMenu(null);
                  }}
                >
                  Draw Horizontal Line @ {fmtPrice(axisMenu.price)}
                </button>
              </div>
            );
          })()}

          {/* Axis Corner Box (Auto-Scale Toggle + Fit Reset — Zero Overlap with Candles!) */}
          <div className="uc-axis-corner" aria-label="Axis controls">
            <button
              type="button"
              className="uc-corner-btn"
              title="Toggle Auto Y-axis scaling"
              aria-pressed={autoScaleY}
              onClick={() => {
                if (autoScaleY) {
                  setAutoScaleY(false);
                  setManualY({ min: minP, max: maxP });
                } else {
                  setAutoScaleY(true);
                  setManualY(null);
                }
              }}
            >
              A
            </button>
            <button
              type="button"
              className="uc-corner-btn"
              title="Reset X and Y axes (Alt+R)"
              onClick={resetAxes}
            >
              Fit
            </button>
          </div>

          <canvas
            ref={canvasRef}
            className={`uc-canvas ${canvasCursorClass}`}
            role="img"
            aria-label={`${symbol} ${timeframe} interactive price chart`}
            onWheel={(e) => {
              e.preventDefault();
              const rect = e.currentTarget.getBoundingClientRect();
              const x = e.clientX - rect.left;
              const y = e.clientY - rect.top;
              const z = zoneAt(x, y);
              const factor = e.deltaY > 0 ? 1.12 : 0.88;
              if (z === "y-axis") {
                zoomY(factor);
              } else {
                setBarsVisible((v) => Math.max(15, Math.min(500, Math.round(v * factor))));
              }
            }}
            onPointerDown={(e) => {
              setBoxSelected(null);
              const rect = e.currentTarget.getBoundingClientRect();
              const x = e.clientX - rect.left;
              const y = e.clientY - rect.top;
              const z = zoneAt(x, y);
              e.currentTarget.setPointerCapture(e.pointerId);
              pointersRef.current.set(e.pointerId, { x, y });

              // Double-tap on Y-axis resets Auto Y; double-tap on X-axis resets X zoom
              const now = Date.now();
              if (z !== "plot" && pointersRef.current.size === 1 && lastTapRef.current.zone === z && now - lastTapRef.current.at < 320) {
                if (z === "y-axis") {
                  setAutoScaleY(true);
                  setManualY(null);
                } else if (z === "x-axis") {
                  setBarsVisible(80);
                  setRightOffset(4);
                }
                lastTapRef.current = { zone: "", at: 0 };
                return;
              }
              lastTapRef.current = { zone: z, at: now };

              // Two-finger pinch controls BOTH X-axis (horizontal spread) and Y-axis (vertical spread)!
              if (pointersRef.current.size === 2) {
                const pts = [...pointersRef.current.values()];
                const dx = Math.abs(pts[1]!.x - pts[0]!.x);
                const dy = Math.abs(pts[1]!.y - pts[0]!.y);
                const dist = Math.hypot(dx, dy);
                pinchRef.current = {
                  startDistX: Math.max(16, dx),
                  startDistY: Math.max(16, dy),
                  startDist: Math.max(16, dist),
                  startBars: barsVisible,
                  startMin: minP,
                  startMax: maxP,
                };
                dragRef.current = null;
                return;
              }

              if (z === "y-axis") {
                setAutoScaleY(false);
                setManualY({ min: minP, max: maxP });
                dragRef.current = { kind: "y-axis", startY: y, startMin: minP, startMax: maxP };
                return;
              }
              if (z === "x-axis") {
                dragRef.current = { kind: "x-axis", startX: x, startBars: barsVisible };
                return;
              }

              if (tool !== "move") {
                placePointAt(x, y, e.ctrlKey || e.metaKey);
                return;
              }

              if (placing) {
                placeOrderAt(x, y);
                return;
              }

              // The × on a trade tag asks before closing or cancelling.
              if (onCloseTrade && !tradeBusy) {
                const hit = tagHitsRef.current.find((r) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);
                if (hit) {
                  setClosingTicket(hit.ticket);
                  return;
                }
              }

              // Hit-test live MT5 SL / TP horizontal lines for direct drag-to-modify
              if (onModifyTradeLine && shownTrades.length > 0 && x < plotW && y < plotH) {
                for (const tr of shownTrades) {
                  if (tr.sl > 0) {
                    const slY = priceToY(tr.sl, minP, maxP, plotH, scaleMode);
                    if (Math.abs(y - slY) <= 10) {
                      dragRef.current = { kind: "trade-line", ticket: tr.ticket, role: "sl" };
                      setDragTradePreview({ ticket: tr.ticket, role: "sl", price: tr.sl });
                      setPendingTradeEdit(null);
                      return;
                    }
                  }
                  if (tr.tp > 0) {
                    const tpY = priceToY(tr.tp, minP, maxP, plotH, scaleMode);
                    if (Math.abs(y - tpY) <= 10) {
                      dragRef.current = { kind: "trade-line", ticket: tr.ticket, role: "tp" };
                      setDragTradePreview({ ticket: tr.ticket, role: "tp", price: tr.tp });
                      setPendingTradeEdit(null);
                      return;
                    }
                  }
                }
              }

              if (onMoveAlert && x < plotW && y < plotH) {
                const near = shownAlerts.find((a) => Math.abs(priceToY(a.price, minP, maxP, plotH, scaleMode) - y) <= 8);
                if (near) {
                  dragRef.current = { kind: "alert", id: near.id, startY: y };
                  return;
                }
              }

              // The chart pans under a drawing until that drawing has been selected.
              if (selected) {
                const point = drawingPixels(selected, drawingGeometry).findIndex((p) => Math.hypot(p.x - x, p.y - y) <= 12);
                if (point >= 0 || hitDrawing(selected, drawingGeometry, x, y)) {
                  dragRef.current = { kind: "drawing", from: selected, point, startX: x, startY: y, moved: false };
                  return;
                }
              }

              dragRef.current = {
                kind: "plot",
                startX: x,
                startY: y,
                startOffset: rightOffset,
                startMin: minP,
                startMax: maxP,
              };
              setCrosshair({ x, y });
            }}
            onPointerMove={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              const x = e.clientX - rect.left;
              const y = e.clientY - rect.top;
              if (!dragRef.current) setHoverZone(zoneAt(x, y));
              if (pointersRef.current.has(e.pointerId)) {
                pointersRef.current.set(e.pointerId, { x, y });
              }

              // Two-finger pinch zoom (X and/or Y axis depending on pinch orientation)
              if (pointersRef.current.size === 2 && pinchRef.current) {
                const pts = [...pointersRef.current.values()];
                const dx = Math.abs(pts[1]!.x - pts[0]!.x);
                const dy = Math.abs(pts[1]!.y - pts[0]!.y);
                const dist = Math.hypot(dx, dy);
                if (dy > dx * 1.6) {
                  // Vertical pinch -> zoom Y-axis price scale
                  const yFactor = pinchRef.current.startDistY / Math.max(16, dy);
                  zoomY(Math.max(0.25, Math.min(4, yFactor)), pinchRef.current.startMin, pinchRef.current.startMax);
                } else {
                  // Horizontal / diagonal pinch -> zoom X-axis time scale
                  const xFactor = pinchRef.current.startDist / Math.max(16, dist);
                  setBarsVisible(Math.max(15, Math.min(480, Math.round(pinchRef.current.startBars * xFactor))));
                }
                return;
              }

              const drag = dragRef.current;
              if (drag?.kind === "trade-line") {
                const newPrice = yToPrice(Math.max(2, Math.min(plotH - 2, y)), minP, maxP, plotH, scaleMode);
                setDragTradePreview({ ticket: drag.ticket, role: drag.role, price: newPrice });
                setCrosshair({ x, y });
                return;
              }
              if (drag?.kind === "alert") {
                if (!dragAlert && Math.abs(y - drag.startY) < 4) return;
                setDragAlert({ id: drag.id, price: yToPrice(Math.max(2, Math.min(plotH - 2, y)), minP, maxP, plotH, scaleMode) });
                return;
              }
              if (drag?.kind === "drawing") {
                if (!drag.moved) {
                  if (Math.hypot(x - drag.startX, y - drag.startY) < 4) return;
                  drag.moved = true;
                  setUndoStack((u) => [...u.slice(-49), drawings]);
                  setRedoStack([]);
                }
                dragDrawing(drag, x, y, e.ctrlKey || e.metaKey);
                return;
              }
              if (drag?.kind === "y-axis") {
                const dy = y - drag.startY;
                const factor = Math.exp(dy * 0.008);
                zoomY(Math.max(0.15, Math.min(8, factor)), drag.startMin, drag.startMax);
                return;
              }
              if (drag?.kind === "x-axis") {
                const dx = x - drag.startX;
                const factor = Math.exp(-dx * 0.007);
                setBarsVisible(Math.max(15, Math.min(500, Math.round(drag.startBars * factor))));
                return;
              }
              if (drag?.kind === "plot") {
                setCrosshair({ x, y });
                const dx = x - drag.startX;
                const deltaBars = dx / Math.max(2, barW);
                setRightOffset(
                  Math.max(
                    -activeBars.length + 10,
                    Math.min(40, Math.round(drag.startOffset - deltaBars)),
                  ),
                );
                // Free vertical panning on Y-axis whenever Auto-scale is unlocked (or drag > 18px vertically!)
                const dy = y - drag.startY;
                if (!autoScaleY || Math.abs(dy) > 22) {
                  const span = drag.startMax - drag.startMin;
                  const dir = scaleMode === "inverted" ? -1 : 1;
                  const deltaPrice = (dy / Math.max(1, plotH)) * span * dir;
                  if (autoScaleY && Math.abs(dy) > 22) setAutoScaleY(false);
                  setManualY({
                    min: drag.startMin + deltaPrice,
                    max: drag.startMax + deltaPrice,
                  });
                }
                return;
              }

              if (x <= plotW && y <= plotH) {
                const effMag = effectiveMagnetMode(magnetMode, e.ctrlKey || e.metaKey);
                if (effMag !== "off") {
                  const snap = snapToBarOhlc({
                    x,
                    y,
                    bars: activeBars,
                    indexOfX,
                    minP,
                    maxP,
                    plotH,
                    scaleMode,
                    mode: effMag,
                  });
                  if (snap.snapped && snap.field) {
                    const bx = xOfIndex(snap.barIndex);
                    setCrosshair({ x: bx, y: snap.y });
                    setMagnetSnap({ x: bx, y: snap.y, field: snap.field, price: snap.price });
                  } else {
                    setCrosshair({ x, y });
                    setMagnetSnap(null);
                  }
                } else {
                  setCrosshair({ x, y });
                  if (magnetSnap) setMagnetSnap(null);
                }
              } else {
                setCrosshair(null);
                if (magnetSnap) setMagnetSnap(null);
              }
            }}
            onPointerUp={(e) => {
              if (dragRef.current?.kind === "trade-line" && dragTradePreview) {
                setPendingTradeEdit(dragTradePreview);
              }
              const pressed = dragRef.current;
              if (pressed?.kind === "alert") {
                if (dragAlert) onMoveAlert?.(dragAlert.id, dragAlert.price);
                setDragAlert(null);
              }
              if (pressed?.kind === "plot") {
                const rect = e.currentTarget.getBoundingClientRect();
                const x = e.clientX - rect.left;
                const y = e.clientY - rect.top;
                if (Math.hypot(x - pressed.startX, y - pressed.startY) < 5) {
                  setSelectedId(drawingAt(shownDrawings, drawingGeometry, x, y)?.id ?? null);
                }
              }
              pointersRef.current.delete(e.pointerId);
              if (pointersRef.current.size < 2) pinchRef.current = null;
              if (pointersRef.current.size === 0) dragRef.current = null;
            }}
            onPointerCancel={(e) => {
              if (dragRef.current?.kind === "trade-line") setDragTradePreview(null);
              if (dragRef.current?.kind === "drawing") changeDrawing(dragRef.current.from);
              setDragAlert(null);
              pointersRef.current.delete(e.pointerId);
              if (pointersRef.current.size < 2) pinchRef.current = null;
              if (pointersRef.current.size === 0) dragRef.current = null;
            }}
            onPointerLeave={(e) => {
              if (e.pointerType === "mouse") {
                dragRef.current = null;
                setDragAlert(null);
                setCrosshair(null);
                setMagnetSnap(null);
              }
            }}
          />
          {typeof WebGL2RenderingContext !== "undefined" && (
            <canvas ref={gpuCanvasRef} className="uc-canvas uc-gpu-canvas" aria-hidden="true" />
          )}
          <ScriptTables scripts={pineOverlays} width={plotW} height={plotH} />
          {seenVolume === "bottom" && size.width > 0 && (
            <ChartBoxFrame
              name="Volume"
              box={volumeBox ?? VOLUME_BOX}
              plotW={plotW}
              plotH={plotH}
              selected={boxSelected === "volume"}
              onSelect={(on) => setBoxSelected(on ? "volume" : null)}
              onChange={setVolumeBox}
              onReset={() => {
                setVolumeBox(null);
                setBoxSelected(null);
              }}
              onRemove={() => {
                pickVolume("off");
                setBoxSelected(null);
              }}
            />
          )}
          {barPlace === "chart" && buySell}
          {canOrder && orders?.waiting && <WaitingCard orders={orders} />}
          {canOrder && orders && askOneClick && !orders.waiting && (
            <OneClickCard orders={orders} onYes={() => setOneClick(orders.account)} onNo={() => setAskOneClick(false)} />
          )}
          {canOrder && orders && !orders.waiting && !askOneClick && draft && orders.quote && size.width > 0 && (
            <>
              <DraftLines
                draft={draft}
                quote={orders.quote}
                terms={orders.terms}
                currency={orders.currency}
                plotW={plotW}
                plotH={plotH}
                yOf={(p) => priceToY(p, minP, maxP, plotH, scaleMode)}
                priceAt={(y) => yToPrice(y, minP, maxP, plotH, scaleMode)}
                onChange={setDraft}
              />
              <OrderCard
                draft={draft}
                quote={orders.quote}
                orders={orders}
                range={maxP - minP}
                shows={(kind) => show[kind as Shown] === true}
                high={priceToY(entryOf(draft, orders.quote), minP, maxP, plotH, scaleMode) > plotH * 0.55}
                onChange={setDraft}
                onCancel={() => setDraft(null)}
                onSend={async () => {
                  const o = await orders.send(orderCommand(draft));
                  if (o.state !== "refused") setDraft(null);
                  return o;
                }}
              />
            </>
          )}
          {size.width > 0 && pinePanes.length > 0 && plotH >= 140 && (
            <ChartBoxFrame
              name="Scripts"
              box={pinePaneBox ?? pineOwn}
              plotW={plotW}
              plotH={plotH}
              selected={boxSelected === "pine"}
              onSelect={(on) => setBoxSelected(on ? "pine" : null)}
              onChange={(b) => placeStudy("pine", b)}
              onReset={() => {
                placeStudy("pine", null);
                setBoxSelected(null);
              }}
            />
          )}
          {size.width > 0 && lowerPanes.map((p) => {
            const box = studyBoxes[p.key];
            return box ? (
              <ChartBoxFrame
                key={p.key}
                name={p.name}
                box={box}
                plotW={plotW}
                plotH={plotH}
                selected={boxSelected === p.key}
                onSelect={(on) => setBoxSelected(on ? p.key : null)}
                onChange={(b) => placeStudy(p.key, b)}
                resetLabel="Own pane"
                onReset={() => {
                  placeStudy(p.key, null);
                  setBoxSelected(null);
                }}
                onRemove={() => removeStudy(p.key)}
              />
            ) : null;
          })}
          {size.width > 0 && ownPanes.slice(0, shownPanes).map((p, n) => (
            <PaneHandle
              key={p.key}
              name={p.name}
              top={plotH + n * oscEach}
              right={axisW}
              onLift={(at) => liftStudy(p.key, at)}
            />
          ))}
        </div>
      </div>

      {barPlace === "bottom" && buySell}

      {/* Bar Replay Controls */}
      {replayActive && (
        <div className="uc-replay-bar">
          <button type="button" className="uc-chip" onClick={() => setReplayPlaying((p) => !p)}>
            {replayPlaying ? "Pause" : "Play"}
          </button>
          <button
            type="button"
            className="uc-chip"
            onClick={() => setReplayCursor((c) => Math.min(bars.length, c + 1))}
          >
            +1
          </button>
          <button
            type="button"
            className="uc-chip"
            onClick={() => setReplayCursor((c) => Math.min(bars.length, c + 5))}
          >
            +5
          </button>
          <button
            type="button"
            className="uc-chip"
            onClick={() => setReplaySpeedMs((s) => (s === 450 ? 220 : s === 220 ? 850 : 450))}
          >
            {replaySpeedMs === 220 ? "2x" : replaySpeedMs === 850 ? "0.5x" : "1x"}
          </button>
          <span className="uc-replay-stat">
            {replayCursor}/{bars.length}
          </span>
          <button
            type="button"
            className="uc-chip uc-btn-buy"
            onClick={() => setPaperPos({ buy: true, entry: lastClose })}
          >
            ▲ Buy
          </button>
          <button
            type="button"
            className="uc-chip uc-btn-sell"
            onClick={() => setPaperPos({ buy: false, entry: lastClose })}
          >
            ▼ Sell
          </button>
          {paperPos && (
            <button
              type="button"
              className="uc-chip"
              onClick={() => {
                setPaperRealized((r) => r + floatingPnl);
                setPaperPos(null);
              }}
            >
              Close ({floatingPnl >= 0 ? "+" : ""}
              {floatingPnl.toFixed(2)})
            </button>
          )}
          <span className="uc-replay-stat uc-spacer">
            P&amp;L{" "}
            <strong>
              {paperRealized + floatingPnl >= 0 ? "+" : ""}
              {(paperRealized + floatingPnl).toFixed(2)}
            </strong>
          </span>
        </div>
      )}

      {/* Live MT5 ATM Preset & Quick-Protection Bar */}
      {(liveLabel || tradeNotice) && (
        <div className="uc-trade-bar" role="region" aria-label="Trade preset and quick protection">
          {onSelectAtm && atmTemplates.length > 0 && (
            <select
              className="uc-select"
              aria-label="Trade preset"
              value={activeAtmId ?? atmTemplates[0]?.id ?? ""}
              onChange={(e) => onSelectAtm(e.target.value)}
            >
              {atmTemplates.map((t) => (
                <option key={t.id} value={t.id}>
                  Preset: {t.name}
                </option>
              ))}
            </select>
          )}
          {onBatchAction && liveTrades.some((t) => !t.isPending) && (
            <>
              <button
                type="button"
                className="uc-chip"
                disabled={tradeBusy}
                onClick={() => {
                  setTradeBusy(true);
                  void onBatchAction("be_winners").finally(() => setTradeBusy(false));
                }}
              >
                Winners to breakeven
              </button>
              {liveTrades.some((t) => !t.isPending && t.pnl > 0) && (
                <button
                  type="button"
                  className="uc-chip uc-btn-buy"
                  disabled={tradeBusy}
                  onClick={() => {
                    const n = liveTrades.filter((t) => !t.isPending && t.pnl > 0).length;
                    if (!window.confirm(`Close all in profit (${n})?`)) return;
                    setTradeBusy(true);
                    void onBatchAction("close_winners").finally(() => setTradeBusy(false));
                  }}
                >
                  Close all in profit
                </button>
              )}
              <button
                type="button"
                className="uc-chip uc-btn-danger"
                disabled={tradeBusy}
                onClick={() => {
                  const n = liveTrades.filter((t) => !t.isPending).length;
                  if (!window.confirm(`Close all ${n} open ${symbol} trades, buys and sells, merged or not?`)) return;
                  setTradeBusy(true);
                  void onBatchAction("flatten_symbol").finally(() => setTradeBusy(false));
                }}
              >
                Close all {symbol}, buys and sells
              </button>
            </>
          )}
          {tradeNotice && <span className="uc-trade-notice uc-spacer">{tradeNotice}</span>}
        </div>
      )}
      {tradePanel && <div className="uc-trade-panel trading">{tradePanel}</div>}

      {/* Selected Long/Short R:R 1-Click Trade Bar */}
      {drawings.some((d) => d.tool === "long_position" || d.tool === "short_position") && (
        <div className="uc-rr-bar">
          {drawings
            .filter(
              (d) =>
                (d.tool === "long_position" || d.tool === "short_position") && d.points.length === 3,
            )
            .slice(-1)
            .map((box) => {
              const isLong = box.tool === "long_position";
              const [b0, b1, b2] = box.points;
              if (!b0 || !b1 || !b2) return null;
              const rr = computeRiskReward(isLong, b0.price, b1.price, b2.price);
              return (
                <div key={box.id} className="uc-sheet-row">
                  <strong>
                    {isLong ? "▲ Buy" : "▼ Sell"} at {fmtPrice(rr.entry)}, stop {fmtPrice(rr.stop)}, target{" "}
                    {fmtPrice(rr.target)}, {rr.rrRatio.toFixed(2)}R
                  </strong>
                  {onPlaceFromBox && (
                    <button
                      type="button"
                      className="primary"
                      onClick={() =>
                        onPlaceFromBox(
                          isLong ? "buy" : "sell",
                          rr.entry,
                          rr.stop,
                          rr.target,
                        )
                      }
                    >
                      Place {isLong ? "Buy" : "Sell"}
                    </button>
                  )}
                </div>
              );
            })}
        </div>
      )}

      {/* Slide-Up Overlay Drawers (Markets, Indicators, Style/Axes, Pine Studio, Order Flow) */}
      {drawer !== "none" && (
        <div
          className="uc-drawer-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setDrawer("none");
          }}
        >
          <div className="uc-drawer" role="dialog" aria-label={DRAWER_WORDS[drawer]}>
            {drawer === "markets" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Markets</span>
                  <input
                    type="search"
                    className="uc-market-search"
                    placeholder="Symbol or formula (e.g. XAUUSD/EURUSD)…"
                    value={marketFilter}
                    onChange={(e) => setMarketFilter(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && isFormulaExpression(marketFilter)) {
                        e.preventDefault();
                        onSymbolChange?.(marketFilter.trim().toUpperCase());
                        setMarketFilter("");
                        setDrawer("none");
                      }
                    }}
                  />
                  {isFormulaExpression(marketFilter) && (
                    <button
                      type="button"
                      className="uc-chip uc-chip-primary"
                      onClick={() => {
                        onSymbolChange?.(marketFilter.trim().toUpperCase());
                        setMarketFilter("");
                        setDrawer("none");
                      }}
                    >
                      Open Formula
                    </button>
                  )}
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Done
                  </button>
                </div>
                <div className="uc-market-grid">
                  {filteredSymbols.map((s) => (
                    <button
                      key={s}
                      type="button"
                      className="uc-market-item"
                      aria-pressed={symbol === s}
                      onClick={() => {
                        onSymbolChange?.(s);
                        setDrawer("none");
                      }}
                    >
                      <span className="uc-market-sym">{s}</span>
                      <span className="uc-market-name">{marketName(s)}</span>
                    </button>
                  ))}
                </div>
              </>
            )}

            {drawer === "views" && onSaveView && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">
                    Saved Views {viewsSyncing ? "· Syncing…" : "· Cloud Synced"}
                  </span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Done
                  </button>
                </div>
                <p className="uc-hint-line">
                  Save any chart layout (market, timeframe, style, indicators &amp; drawings) and quick-open the exact same view on Web, Android, and Desktop.
                </p>
                <div className="uc-views-save-row">
                  <input
                    type="text"
                    className="uc-market-search"
                    placeholder={`Name view (e.g. ${symbol} London ${SHORT_TF[timeframe]})`}
                    value={viewNameDraft}
                    onChange={(e) => setViewNameDraft(e.target.value)}
                  />
                  <button
                    type="button"
                    className="uc-chip uc-chip-primary"
                    disabled={viewsSyncing || !viewNameDraft.trim()}
                    onClick={() => {
                      const next: SavedChartView = {
                        id: `v-${Date.now()}`,
                        name: viewNameDraft.trim(),
                        symbol,
                        timeframe,
                        style,
                        scaleMode,
                        overlays: { ...overlays },
                        oscPane,
                        volumeDock,
                        volumeBox,
                        studyBoxes: { ...studyBoxes },
                        studies: [...studies],
                        studySettings: { ...settings },
                        hidden: [...hidden],
                        pineScripts: pineScripts.map((p) => ({ ...p })),
                        drawings: [...drawings],
                        updatedMs: Date.now(),
                      };
                      onSaveView(next, "create");
                      setViewNameDraft("");
                    }}
                  >
                    Save New
                  </button>
                  {activeViewId && savedViews.some((v) => v.id === activeViewId) && (
                    <button
                      type="button"
                      className="uc-chip"
                      disabled={viewsSyncing}
                      onClick={() => {
                        const existing = savedViews.find((v) => v.id === activeViewId);
                        if (!existing) return;
                        onSaveView(
                          {
                            ...existing,
                            symbol,
                            timeframe,
                            style,
                            scaleMode,
                            overlays: { ...overlays },
                            oscPane,
                            volumeDock,
                            volumeBox,
                            studyBoxes: { ...studyBoxes },
                            studies: [...studies],
                        studySettings: { ...settings },
                            hidden: [...hidden],
                            pineScripts: pineScripts.map((p) => ({ ...p })),
                            drawings: [...drawings],
                            updatedMs: Date.now(),
                          },
                          "update",
                        );
                      }}
                    >
                      Update Current
                    </button>
                  )}
                </div>

                {savedViews.length > 3 && (
                  <input
                    type="search"
                    className="uc-market-search"
                    placeholder="Quick-open filter…"
                    value={viewFilter}
                    onChange={(e) => setViewFilter(e.target.value)}
                  />
                )}

                {savedViews.length === 0 ? (
                  <p className="uc-hint-line">
                    No saved views yet. Name this chart above and click Save New.
                  </p>
                ) : (
                  <div className="uc-views-list">
                    {savedViews
                      .filter((v) => {
                        const q = viewFilter.trim().toLowerCase();
                        return (
                          !q ||
                          v.name.toLowerCase().includes(q) ||
                          v.symbol.toLowerCase().includes(q)
                        );
                      })
                      .map((v) => {
                        const isActive = v.id === activeViewId;
                        return (
                          <div
                            key={v.id}
                            className={`uc-view-card${isActive ? " is-active" : ""}`}
                          >
                            <button
                              type="button"
                              className="uc-view-open"
                              onClick={() => {
                                onSymbolChange?.(v.symbol);
                                onTimeframeChange?.(v.timeframe);
                                setStyle(v.style);
                                setScaleMode(v.scaleMode);
                                setOverlays({ ...v.overlays });
                                setOscPane(v.oscPane);
                                setVolumeDock(v.volumeDock);
                                setVolumeBox(v.volumeBox ?? null);
                                setStudyBoxes({ ...v.studyBoxes });
                                setBoxSelected(null);
                                setStudies([...new Set(v.studies ?? [])].sort());
                                setSettings({ ...v.studySettings });
                                setHidden(v.hidden ?? []);
                                if (v.pineScripts) onApplyPineScripts?.(v.pineScripts);
                                setDrawings([...v.drawings]);
                                setUndoStack([]);
                                setRedoStack([]);
                                onActivateView?.(v.id);
                                setDrawer("none");
                              }}
                            >
                              <strong>
                                {isActive ? "● " : ""}
                                {v.name}
                              </strong>
                              <span>
                                {v.symbol} · {SHORT_TF[v.timeframe]} · {summarizeViewIndicators(v)}
                              </span>
                            </button>
                            {onDeleteView && (
                              <button
                                type="button"
                                className="uc-chip"
                                aria-label={`Delete view ${v.name}`}
                                onClick={() => onDeleteView(v.id)}
                              >
                                ×
                              </button>
                            )}
                          </div>
                        );
                      })}
                  </div>
                )}
              </>
            )}

            {drawer === "indicators" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Scripts and studies</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Done
                  </button>
                </div>
                <div className="uc-sheet-row">
                  <input
                    type="search"
                    className="uc-market-search"
                    aria-label="Search scripts and studies"
                    placeholder={scripts ? "My scripts, the marketplace, studies" : "Search studies"}
                    value={studyFilter}
                    onChange={(e) => setStudyFilter(e.target.value)}
                  />
                  {onOpenScripts && (
                    <>
                      <button type="button" className="uc-chip uc-chip-primary" onClick={() => { onOpenScripts("editor"); setDrawer("pine"); }}>Write a Pine script</button>
                      <button type="button" className="uc-chip" onClick={() => { onOpenScripts("marketplace"); setDrawer("pine"); }}>Full marketplace</button>
                    </>
                  )}
                  <button type="button" className="uc-chip" disabled={legendRows.length === 0} onClick={hideAll}>{allHidden ? "Show all" : "Hide all"}</button>
                </div>
                {scripts && (
                  <ScriptFinder
                    {...scripts}
                    query={studyFilter}
                    onEdit={scripts.onEdit && ((id) => { scripts.onEdit?.(id); setDrawer("pine"); })}
                  />
                )}
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">On the candles</span>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.ema20} onClick={() => toggleOverlay("ema20")}>
                    <span className="uc-dot uc-dot-ema20" /> {ownName(settings, "ema20")}
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.ema50} onClick={() => toggleOverlay("ema50")}>
                    <span className="uc-dot uc-dot-ema50" /> {ownName(settings, "ema50")}
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.ema200} onClick={() => toggleOverlay("ema200")}>
                    <span className="uc-dot uc-dot-ema200" /> {ownName(settings, "ema200")}
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.sma20} onClick={() => toggleOverlay("sma20")}>
                    <span className="uc-dot uc-dot-sma20" /> {ownName(settings, "sma20")}
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.bollinger} onClick={() => toggleOverlay("bollinger")}>
                    <span className="uc-dot uc-dot-bb" /> Bollinger
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.vwap} onClick={() => toggleOverlay("vwap")}>
                    <span className="uc-dot uc-dot-vwap" /> VWAP
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.supertrend} onClick={() => toggleOverlay("supertrend")}>
                    <span className="uc-dot uc-dot-st" /> SuperTrend
                  </button>
                  <button type="button" className="uc-ind-pill" aria-pressed={overlays.levels} onClick={() => toggleOverlay("levels")}>
                    <span className="uc-dot uc-dot-lvl" /> PDH / PDL / DO
                  </button>
                </div>
                {loadCompare && (
                  <div className="uc-sheet-row">
                    <span className="uc-sheet-label">Compare with</span>
                    <select
                      aria-label="Compare with"
                      className="uc-compare"
                      value={compareSymbol}
                      onChange={(e) => setCompareSymbol(e.target.value)}
                    >
                      <option value="">No other market</option>
                      {symbols
                        .filter((s) => s !== symbol)
                        .map((s) => (
                          <option key={s} value={s}>
                            {s}
                          </option>
                        ))}
                    </select>
                    {compareFailed && <span role="status">No prices for {compareSymbol} right now.</span>}
                  </div>
                )}
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">Below them</span>
                  {(
                    [
                      ["none", "Off"],
                      ["rsi", ownName(settings, "rsi")],
                      ["macd", ownName(settings, "macd")],
                      ["atr", ownName(settings, "atr")],
                    ] as const
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      className="uc-ind-pill"
                      aria-pressed={oscPane === id}
                      onClick={() => pickOsc(id)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                {!studyEngine && <p className="uc-hint-line" role="status">{studiesUnavailable ? "Studies could not load. Refresh to try again." : "Loading studies"}</p>}
                {studyEngine && studyGroups.length === 0 && <p className="uc-hint-line">No study matches that.</p>}
                {studyGroups.map(([group, list]) => (
                  <div className="uc-sheet-row" key={group}>
                    <span className="uc-sheet-label">{group}</span>
                    {list.map((s) => (
                      <button key={s.key} type="button" className="uc-ind-pill" title={s.about} aria-pressed={studies.includes(s.key)} onClick={() => toggleStudy(s.key)}>
                        {s.name}
                      </button>
                    ))}
                  </div>
                ))}
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">Volume</span>
                  {(
                    [
                      ["right", "Profile, right"],
                      ["left", "Profile, left"],
                      ["bottom", "Bars"],
                      ["off", "Off"],
                    ] as const
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      className="uc-ind-pill"
                      aria-pressed={volumeDock === id}
                      onClick={() => pickVolume(id)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                {orderflowPanel && (
                  <div className="uc-sheet-row">
                    <span className="uc-sheet-label">Order Flow</span>
                    <button
                      type="button"
                      className="uc-ind-pill"
                      onClick={() => setDrawer("orderflow")}
                    >
                      Open Order Flow &amp; Tape →
                    </button>
                  </div>
                )}
              </>
            )}

            {drawer === "style" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Chart layout</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Done
                  </button>
                </div>
                {layoutPanel}
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">Candles</span>
                  {STYLES.map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      className="uc-ind-pill"
                      aria-pressed={style === s.id}
                      onClick={() => setStyle(s.id)}
                    >
                      {s.label}
                    </button>
                  ))}
                </div>
                {orders && (
                  <div className="uc-sheet-row">
                    <span className="uc-sheet-label">Buy and Sell</span>
                    {([["top", "Top"], ["bottom", "Bottom"], ["chart", "On the chart"], ["hidden", "Hidden"]] as const).map(([id, label]) => (
                      <button key={id} type="button" className="uc-ind-pill" aria-pressed={barPlace === id} onClick={() => setTradeBar(id)}>
                        {label}
                      </button>
                    ))}
                    {canOrder && (
                      <button
                        type="button"
                        className="uc-ind-pill"
                        aria-pressed={oneClick}
                        disabled={!oneClick && Boolean(orders.blocked)}
                        onClick={() => {
                          if (oneClick) return setOneClick("");
                          setAskOneClick(true);
                          setDrawer("none");
                        }}
                      >
                        Send without asking (1-click)
                      </button>
                    )}
                  </div>
                )}
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">Price scale</span>
                  {(["linear", "log", "percent", "indexed100", "inverted"] as ScaleMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      className="uc-ind-pill"
                      aria-pressed={scaleMode === m}
                      onClick={() => setScaleMode(m)}
                    >
                      {m === "linear"
                        ? "Linear"
                        : m === "log"
                          ? "Log (Alt+L)"
                          : m === "percent"
                            ? "Percent % (Alt+P)"
                            : m === "indexed100"
                              ? "Indexed 100"
                              : "Inverted (Alt+I)"}
                    </button>
                  ))}
                  <button
                    type="button"
                    className="uc-ind-pill"
                    aria-pressed={autoScaleY}
                    onClick={() => {
                      if (autoScaleY) {
                        setAutoScaleY(false);
                        setManualY({ min: minP, max: maxP });
                      } else {
                        setAutoScaleY(true);
                        setManualY(null);
                      }
                    }}
                  >
                    Auto Scale: {autoScaleY ? "On" : "Free"}
                  </button>
                  <button type="button" className="uc-ind-pill" onClick={resetAxes}>
                    Reset Both Axes
                  </button>
                </div>
                <ShowList rail={wide} ranges={likely?.on === true} show={show} volume={seenVolume !== "off"} onShow={flip} onVolume={() => pickVolume(seenVolume === "off" ? lastVolume.current : "off")} onReset={standard} />
                <div className="uc-sheet-row">
                  <span className="uc-sheet-label">Drawn by</span>
                  <span className="uc-chip">
                    {gpuActive ? "Graphics card" : "Processor"}
                  </span>
                </div>
                <div className="uc-sheet-row" role="group" aria-label="Colours for profit and loss">
                  <span className="uc-sheet-label">Colours for profit and loss</span>
                  {(Object.keys(PALETTE_LABEL) as PaletteChoice[]).map((p) => (
                    <button
                      key={p}
                      type="button"
                      className="uc-ind-pill"
                      aria-pressed={palette === p}
                      onClick={() => setPalette(p)}
                    >
                      {PALETTE_LABEL[p]}
                    </button>
                  ))}
                  <span className="uc-palette-sample" aria-hidden="true">
                    <span className="uc-hud-up">▲ +1.20</span> <span className="uc-hud-down">▼ −0.80</span>
                  </span>
                </div>
                <p className="uc-hint-line">
                  Drag the right price axis up/down to stretch price, drag the bottom time axis left/right to zoom time, pinch with 2 fingers, or double-tap either axis to auto-fit.
                </p>
              </>
            )}

            {drawer === "order" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Place an order on the chart</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>Close</button>
                </div>
                <OrderKinds
                  why={!orders ? "Connect an account to place orders." : orders.blocked ?? (orders.waiting ? "An earlier order has had no answer." : orders.quote ? null : "Waiting for a live price.")}
                  tradeHref={tradeHref}
                  onPick={(o) => {
                    setPlacing({ ...o, symbol });
                    setPlaceHint("");
                    setTool("move");
                    setSelectedId(null);
                    setDraft(null);
                    // An order cannot be watched while orders are hidden.
                    setShow((v) => ({ ...v, trades: true }));
                    setDrawer("none");
                  }}
                />
              </>
            )}

            {drawer === "study" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">{nameOf(settingsFor)}</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>Done</button>
                </div>
                {settingRefused && <p className="uc-hint-line" role="alert">▲ {settingRefused}</p>}
                <ScriptSettings
                  key={`${settingsFor} ${settingRefused}`}
                  inputs={fieldsOf(specOf(settingsFor) ?? {}, settings[settingsFor])}
                  values={{}}
                  onChange={(values) => setOnStudy(settingsFor, values)}
                />
                <div className="uc-sheet-row">
                  <button type="button" className="uc-chip" disabled={!settings[settingsFor]} onClick={() => { setSettingRefused(""); setSettings(({ [settingsFor]: _, ...rest }) => rest); }}>Back to usual</button>
                  <button
                    type="button"
                    className="uc-chip"
                    onClick={() => {
                      if (Object.hasOwn(OVERLAY_WORDS, settingsFor)) toggleOverlay(settingsFor as keyof OverlayFlags);
                      else removeStudy(settingsFor);
                      setDrawer("none");
                    }}
                  >
                    Take off the chart
                  </button>
                </div>
              </>
            )}

            {drawer === "script" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">{(settingsScript ?? settingsInstalled)?.title ?? "Script settings"}</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>Done</button>
                </div>
                {scriptRuns[settingsFor]?.problem && <p className="uc-hint-line" role="status">▲ {scriptRuns[settingsFor]?.problem}</p>}
                {(settingsScript ?? settingsInstalled) && onScriptInputs && (
                  scriptRuns[settingsFor] ? (
                    <ScriptSettings
                      key={settingsFor}
                      inputs={scriptRuns[settingsFor]!.inputs}
                      values={settingsScript?.inputs ?? settingsInstalled?.values ?? {}}
                      onChange={(values) => onScriptInputs(settingsFor, values)}
                    />
                  ) : (
                    <p className="uc-hint-line">Show the script on the chart to see its settings.</p>
                  )
                )}
                <div className="uc-sheet-row">
                  {settingsScript && onEditPineScript && (
                    <button type="button" className="uc-chip" onClick={() => { onEditPineScript(settingsScript); setDrawer("pine"); }}>Open the code</button>
                  )}
                  {settingsInstalled && <span className="uc-hint-line">Installed from the marketplace.</span>}
                  {onRemovePineScript && (
                    <button type="button" className="uc-chip" onClick={() => { unhide(`script:${settingsFor}`); onRemovePineScript(settingsFor); setDrawer("none"); }}>Take off the chart</button>
                  )}
                </div>
              </>
            )}

            {drawer === "pine" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Pine script</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Close
                  </button>
                </div>
                {pinePanel}
              </>
            )}

            {drawer === "orderflow" && (
              <>
                <div className="uc-sheet-head">
                  <span className="uc-sheet-title">Order flow</span>
                  <button type="button" className="uc-chip" onClick={() => setDrawer("none")}>
                    Close
                  </button>
                </div>
                {orderflowPanel}
              </>
            )}
          </div>
        </div>
      )}

      {/* TradingView-style Bottom Dock Bar (Every Core Tool Visible in 1 Tap!) */}
      <div className="uc-bottom-bar" role="toolbar" aria-label="Chart actions">
        <button
          type="button"
          className="uc-dock-btn"
          aria-pressed={drawer === "indicators"}
          onClick={() => toggleDrawer("indicators")}
        >
          <span>Studies</span>
          {legendRows.length > 0 && <span className="uc-badge">{legendRows.length}</span>}
        </button>
        <button
          type="button"
          className="uc-dock-btn"
          aria-pressed={railOpen || tool !== "move"}
          onClick={() => {
            setDrawRailOpen(!railOpen);
            if (railOpen && show.tools && wide) setShow((s) => ({ ...s, tools: false }));
          }}
        >
          <span>Draw</span>
          {drawings.length > 0 && <span className="uc-badge">{drawings.length}</span>}
        </button>
        <button
          type="button"
          className="uc-dock-btn"
          aria-pressed={drawer === "style"}
          onClick={() => toggleDrawer("style")}
        >
          <span>Layout</span>
        </button>
        <button
          type="button"
          className="uc-dock-btn"
          aria-pressed={replayActive}
          onClick={() => {
            if (!replayActive) {
              setReplayCursor(Math.max(30, Math.floor(bars.length * 0.6)));
              setReplayActive(true);
              setReplayPlaying(false);
            } else {
              setReplayActive(false);
              setReplayPlaying(false);
              setPaperPos(null);
            }
          }}
        >
          <span>Replay</span>
        </button>
        <Link to="/trade" className="uc-dock-btn">
          <span>Trades ↗</span>
        </Link>
      </div>
    </div>
  );
}
