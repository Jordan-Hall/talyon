// Homegrown zero-dependency HiDPI Canvas charting engine (Kedge Web Chart).
//
// Replaces third-party chart libraries so there is zero external chart licence
// or attribution requirement anywhere in the product while preserving silky
// 60-240fps rendering, magnetic crosshair + OHLC HUD, drag-pan, wheel zoom,
// price-scale drag, line overlays, price lines, markers, and exact logical
// coordinates for the order-flow heatmap and CVD pane.

export enum LineStyle {
  Solid = 0,
  Dotted = 1,
  Dashed = 2,
}

export interface CandlePoint {
  time: number; // UTC epoch seconds
  open: number;
  high: number;
  low: number;
  close: number;
}

export interface LinePoint {
  time: number; // UTC epoch seconds
  value: number;
}

export interface ChartMarker {
  time: number;
  position: "aboveBar" | "belowBar" | "inBar";
  shape: "circle" | "square" | "arrowUp" | "arrowDown";
  color: string;
  text?: string;
  size?: number;
}

export interface PriceLineOptions {
  price: number;
  title?: string;
  color: string;
  lineStyle?: LineStyle;
  lineWidth?: number;
  axisLabelVisible?: boolean;
}

export interface PriceLineHandle {
  readonly id: number;
  options: PriceLineOptions;
}

export interface LogicalRange {
  from: number;
  to: number;
}

export interface KedgeChartOptions {
  textColor?: string;
  gridColor?: string;
  showGrid?: boolean;
  rightOffset?: number;
  precision?: number;
  showOhlcHud?: boolean;
  showLastPriceLine?: boolean;
}

export interface CandleStyleOptions {
  upColor?: string;
  downColor?: string;
  borderUpColor?: string;
  borderDownColor?: string;
  wickUpColor?: string;
  wickDownColor?: string;
  borderVisible?: boolean;
  priceLineVisible?: boolean;
  precision?: number;
}

export interface LineSeriesOptions {
  color?: string;
  lineWidth?: number;
  lineStyle?: LineStyle;
  visible?: boolean;
}

export interface KedgeLineSeries {
  setData(points: readonly LinePoint[]): void;
  applyOptions(opts: Partial<LineSeriesOptions>): void;
}

export interface KedgeCandleSeries {
  setData(bars: readonly CandlePoint[]): void;
  update(bar: CandlePoint): void;
  applyOptions(opts: Partial<CandleStyleOptions>): void;
  setMarkers(markers: readonly ChartMarker[]): void;
  createPriceLine(opts: PriceLineOptions): PriceLineHandle;
  removePriceLine(handle: PriceLineHandle): void;
  priceToCoordinate(price: number): number | null;
  coordinateToPrice(y: number): number | null;
}

export interface KedgeTimeScale {
  width(): number;
  logicalToCoordinate(logical: number): number | null;
  coordinateToLogical(x: number): number | null;
  getVisibleLogicalRange(): LogicalRange | null;
  setVisibleLogicalRange(range: LogicalRange): void;
  fitContent(): void;
  scrollToRealTime(): void;
  subscribeVisibleLogicalRangeChange(fn: () => void): void;
  subscribeSizeChange(fn: () => void): void;
}

export interface KedgeChart {
  candles(): KedgeCandleSeries;
  addLineSeries(opts?: LineSeriesOptions): KedgeLineSeries;
  removeLineSeries(series: KedgeLineSeries): void;
  timeScale(): KedgeTimeScale;
  paneHeight(): number;
  applyOptions(opts: Partial<KedgeChartOptions>): void;
  subscribeCrosshairMove(fn: () => void): void;
  remove(): void;
}

const PRICE_AXIS_W = 68;
const TIME_AXIS_H = 26;
const MIN_BARS_VISIBLE = 8;
const MAX_BARS_VISIBLE = 1500;
const PAD_TOP_RATIO = 0.08;
const PAD_BOTTOM_RATIO = 0.08;

/** Computes human-friendly price grid steps (1, 2, 2.5, 5 × 10^n). */
export function niceStep(range: number, targetTicks: number): number {
  if (!Number.isFinite(range) || range <= 0 || targetTicks <= 0) return 1;
  const rough = range / targetTicks;
  const pow = 10 ** Math.floor(Math.log10(rough));
  const norm = rough / pow;
  const mult = norm < 1.5 ? 1 : norm < 2.25 ? 2 : norm < 3.5 ? 2.5 : norm < 7.5 ? 5 : 10;
  return mult * pow;
}

/** Formats a UTC epoch seconds timestamp cleanly for the bottom axis. */
export function formatAxisTime(sec: number, spanSec: number): string {
  const d = new Date(sec * 1000);
  const dd = String(d.getUTCDate()).padStart(2, "0");
  const mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getUTCMonth()] ?? "";
  const hh = String(d.getUTCHours()).padStart(2, "0");
  const mm = String(d.getUTCMinutes()).padStart(2, "0");
  if (spanSec >= 86400 * 5) return `${dd} ${mon}`;
  if (d.getUTCHours() === 0 && d.getUTCMinutes() === 0) return `${dd} ${mon}`;
  return `${hh}:${mm}`;
}

export function formatCrosshairTime(sec: number): string {
  const d = new Date(sec * 1000);
  const dd = String(d.getUTCDate()).padStart(2, "0");
  const mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getUTCMonth()] ?? "";
  const hh = String(d.getUTCHours()).padStart(2, "0");
  const mm = String(d.getUTCMinutes()).padStart(2, "0");
  return `${dd} ${mon} ${hh}:${mm}`;
}

/**
 * Fallback only: the decimals to print when no caller gave a `precision`,
 * guessed from the size of the last close. Callers that know the symbol's
 * digits (the broker spec) must pass them as `precision`, on the chart or on
 * the candle series; this is never right for, say, a 2-digit index near 100.
 */
export function inferPrecision(bars: readonly CandlePoint[]): number {
  const sample = bars.at(-1)?.close ?? 100;
  if (!Number.isFinite(sample) || sample <= 0) return 2;
  if (sample < 10) return 5;
  if (sample < 200) return 3;
  return 2;
}

interface InternalLine {
  api: KedgeLineSeries;
  points: LinePoint[];
  opts: Required<LineSeriesOptions>;
}

export function createKedgeChart(container: HTMLElement, initial?: KedgeChartOptions): KedgeChart {
  const canvas = document.createElement("canvas");
  canvas.style.display = "block";
  canvas.style.width = "100%";
  canvas.style.height = "100%";
  canvas.style.touchAction = "none";
  canvas.style.userSelect = "none";
  container.appendChild(canvas);

  const ctx = canvas.getContext("2d");

  let opts: Required<KedgeChartOptions> = {
    textColor: initial?.textColor ?? "#c9d1d9",
    gridColor: initial?.gridColor ?? "#21262d",
    showGrid: initial?.showGrid ?? true,
    rightOffset: initial?.rightOffset ?? 6,
    precision: initial?.precision ?? -1,
    showOhlcHud: initial?.showOhlcHud ?? true,
    showLastPriceLine: initial?.showLastPriceLine ?? true,
  };

  let candleStyle: Required<CandleStyleOptions> = {
    upColor: "#3fb950",
    downColor: "#f85149",
    borderUpColor: "#3fb950",
    borderDownColor: "#f85149",
    wickUpColor: "#3fb950",
    wickDownColor: "#f85149",
    borderVisible: false,
    priceLineVisible: opts.showLastPriceLine,
    precision: opts.precision,
  };

  let bars: CandlePoint[] = [];
  let timeToIndex = new Map<number, number>();
  let markers: ChartMarker[] = [];
  let priceLines: PriceLineHandle[] = [];
  let nextPriceLineId = 1;
  const lineSeriesList: InternalLine[] = [];

  let cssW = Math.max(1, container.clientWidth || 640);
  let cssH = Math.max(1, container.clientHeight || 360);
  let visibleRange: LogicalRange | null = null;

  // Manual Y-axis scaling state (null = auto-fit visible candles)
  let manualPriceRange: { lo: number; hi: number } | null = null;
  let lastPriceBounds = { lo: 0, hi: 100 };

  let hoverX: number | null = null;
  let hoverY: number | null = null;
  let dragging: { kind: "pan"; startX: number; from: number; to: number } | { kind: "scale"; startY: number; lo: number; hi: number } | null = null;

  const rangeListeners = new Set<() => void>();
  const sizeListeners = new Set<() => void>();
  const crosshairListeners = new Set<() => void>();

  let rafId = 0;
  let destroyed = false;

  const plotW = () => Math.max(1, cssW - PRICE_AXIS_W);
  const plotH = () => Math.max(1, cssH - TIME_AXIS_H);

  function rebuildIndex() {
    timeToIndex = new Map();
    for (let i = 0; i < bars.length; i++) {
      timeToIndex.set(bars[i]!.time, i);
    }
  }

  /** The caller's digits when given (series first, then chart); inferPrecision only when neither was. */
  function effectivePrecision(): number {
    if (candleStyle.precision >= 0) return candleStyle.precision;
    if (opts.precision >= 0) return opts.precision;
    return inferPrecision(bars);
  }

  function computePriceBounds(): { lo: number; hi: number } {
    if (manualPriceRange) {
      lastPriceBounds = manualPriceRange;
      return manualPriceRange;
    }
    if (!bars.length || !visibleRange) return lastPriceBounds;
    const startIdx = Math.max(0, Math.floor(visibleRange.from) - 1);
    const endIdx = Math.min(bars.length - 1, Math.ceil(visibleRange.to) + 1);
    let lo = Infinity;
    let hi = -Infinity;
    for (let i = startIdx; i <= endIdx; i++) {
      const b = bars[i]!;
      if (b.low < lo) lo = b.low;
      if (b.high > hi) hi = b.high;
    }
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) {
      for (const b of bars) {
        if (b.low < lo) lo = b.low;
        if (b.high > hi) hi = b.high;
      }
    }
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) return lastPriceBounds;
    if (hi <= lo) {
      const pad = Math.max(Math.abs(lo) * 0.002, 0.5);
      lo -= pad;
      hi += pad;
    } else {
      const span = hi - lo;
      lo -= span * PAD_BOTTOM_RATIO;
      hi += span * PAD_TOP_RATIO;
    }
    lastPriceBounds = { lo, hi };
    return lastPriceBounds;
  }

  function logicalToX(logical: number): number | null {
    if (!visibleRange) return null;
    const span = visibleRange.to - visibleRange.from;
    if (span <= 0) return null;
    return ((logical - visibleRange.from) / span) * plotW();
  }

  function xToLogical(x: number): number | null {
    if (!visibleRange) return null;
    const w = plotW();
    if (w <= 0) return null;
    return visibleRange.from + (x / w) * (visibleRange.to - visibleRange.from);
  }

  function priceToY(price: number): number | null {
    if (!Number.isFinite(price)) return null;
    const { lo, hi } = computePriceBounds();
    const span = hi - lo;
    if (span <= 0) return null;
    return ((hi - price) / span) * plotH();
  }

  function yToPrice(y: number): number | null {
    const h = plotH();
    if (h <= 0) return null;
    const { lo, hi } = computePriceBounds();
    return hi - (y / h) * (hi - lo);
  }

  function notifyRange() {
    for (const fn of rangeListeners) fn();
  }

  function notifySize() {
    for (const fn of sizeListeners) fn();
  }

  function notifyCrosshair() {
    for (const fn of crosshairListeners) fn();
  }

  function scheduleDraw() {
    if (destroyed || rafId) return;
    rafId = requestAnimationFrame(() => {
      rafId = 0;
      draw();
    });
  }

  function setDash(c: CanvasRenderingContext2D, style: LineStyle) {
    if (style === LineStyle.Dashed) c.setLineDash([5, 4]);
    else if (style === LineStyle.Dotted) c.setLineDash([2, 3]);
    else c.setLineDash([]);
  }

  function findBarIndexByTime(time: number): number | null {
    const exact = timeToIndex.get(time);
    if (exact !== undefined) return exact;
    if (!bars.length) return null;
    let lo = 0;
    let hi = bars.length - 1;
    if (time <= bars[0]!.time) return 0;
    if (time >= bars[hi]!.time) return hi;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const t = bars[mid]!.time;
      if (t === time) return mid;
      if (t < time) lo = mid + 1;
      else hi = mid - 1;
    }
    return Math.max(0, lo - 1);
  }

  function draw() {
    if (destroyed || !ctx) return;
    const dpr = Math.max(1, window.devicePixelRatio || 1);
    const pxW = Math.round(cssW * dpr);
    const pxH = Math.round(cssH * dpr);
    if (canvas.width !== pxW || canvas.height !== pxH) {
      canvas.width = pxW;
      canvas.height = pxH;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cssW, cssH);

    const w = plotW();
    const h = plotH();
    const digits = effectivePrecision();
    const bounds = computePriceBounds();
    const range = visibleRange;

    // 1. Grid + Right Price Axis
    const tickStep = niceStep(bounds.hi - bounds.lo, Math.max(3, Math.floor(h / 48)));
    const firstTick = Math.ceil(bounds.lo / tickStep) * tickStep;

    ctx.font = "11px ui-monospace, SFMono-Regular, Menlo, monospace";
    ctx.textBaseline = "middle";
    ctx.textAlign = "left";

    for (let price = firstTick; price <= bounds.hi; price += tickStep) {
      const y = priceToY(price);
      if (y === null || y < 6 || y > h - 6) continue;
      const sy = Math.round(y) + 0.5;
      if (opts.showGrid) {
        ctx.strokeStyle = opts.gridColor;
        ctx.lineWidth = 1;
        ctx.setLineDash([]);
        ctx.beginPath();
        ctx.moveTo(0, sy);
        ctx.lineTo(w, sy);
        ctx.stroke();
      }
      ctx.fillStyle = opts.textColor;
      ctx.fillText(price.toFixed(digits), w + 6, sy);
    }

    // Vertical grid & bottom time axis
    if (range && bars.length > 0) {
      const spanBars = Math.max(1, range.to - range.from);
      const maxLabels = Math.max(2, Math.floor(w / 84));
      const idxStep = Math.max(1, Math.ceil(spanBars / maxLabels));
      const startIdx = Math.max(0, Math.floor(range.from / idxStep) * idxStep);
      const endIdx = Math.min(bars.length - 1, Math.ceil(range.to));
      const spanSec =
        bars.length > 1
          ? Math.abs((bars[Math.min(bars.length - 1, Math.max(0, Math.round(range.to)))]!.time) - bars[Math.max(0, Math.min(bars.length - 1, Math.round(range.from)))]!.time)
          : 3600;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      for (let i = startIdx; i <= endIdx; i += idxStep) {
        const x = logicalToX(i);
        if (x === null || x < 24 || x > w - 24) continue;
        const sx = Math.round(x) + 0.5;
        if (opts.showGrid) {
          ctx.strokeStyle = opts.gridColor;
          ctx.lineWidth = 1;
          ctx.setLineDash([]);
          ctx.beginPath();
          ctx.moveTo(sx, 0);
          ctx.lineTo(sx, h);
          ctx.stroke();
        }
        ctx.fillStyle = opts.textColor;
        ctx.fillText(formatAxisTime(bars[i]!.time, spanSec), sx, h + TIME_AXIS_H / 2);
      }
    }

    // Axis separator lines
    ctx.strokeStyle = opts.gridColor;
    ctx.lineWidth = 1;
    ctx.setLineDash([]);
    ctx.beginPath();
    ctx.moveTo(Math.round(w) + 0.5, 0);
    ctx.lineTo(Math.round(w) + 0.5, h);
    ctx.moveTo(0, Math.round(h) + 0.5);
    ctx.lineTo(cssW, Math.round(h) + 0.5);
    ctx.stroke();

    // Clip to plot area for candles, overlays, price lines, markers
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, w, h);
    ctx.clip();

    // 2. Candlesticks
    if (range && bars.length > 0) {
      const pxPerBar = w / Math.max(1, range.to - range.from);
      const bodyW = Math.max(1, Math.min(28, Math.floor(pxPerBar * 0.72)));
      const halfBody = bodyW / 2;
      const startIdx = Math.max(0, Math.floor(range.from) - 1);
      const endIdx = Math.min(bars.length - 1, Math.ceil(range.to) + 1);

      for (let i = startIdx; i <= endIdx; i++) {
        const b = bars[i]!;
        const x = logicalToX(i);
        const yO = priceToY(b.open);
        const yH = priceToY(b.high);
        const yL = priceToY(b.low);
        const yC = priceToY(b.close);
        if (x === null || yO === null || yH === null || yL === null || yC === null) continue;
        const up = b.close >= b.open;
        const sx = Math.round(x) + 0.5;
        const top = Math.min(yO, yC);
        const bot = Math.max(yO, yC);
        const bodyH = Math.max(1, bot - top);

        // Wick
        ctx.strokeStyle = up ? candleStyle.wickUpColor : candleStyle.wickDownColor;
        ctx.lineWidth = 1;
        ctx.setLineDash([]);
        ctx.beginPath();
        ctx.moveTo(sx, yH);
        ctx.lineTo(sx, yL);
        ctx.stroke();

        // Body
        const fill = up ? candleStyle.upColor : candleStyle.downColor;
        if (fill !== "transparent" && fill !== "rgba(0,0,0,0)") {
          ctx.fillStyle = fill;
          ctx.fillRect(Math.round(x - halfBody), Math.round(top), bodyW, Math.max(1, Math.round(bodyH)));
        }
        if (candleStyle.borderVisible) {
          ctx.strokeStyle = up ? candleStyle.borderUpColor : candleStyle.borderDownColor;
          ctx.lineWidth = 1;
          ctx.strokeRect(
            Math.round(x - halfBody) + 0.5,
            Math.round(top) + 0.5,
            Math.max(1, bodyW - 1),
            Math.max(1, Math.round(bodyH) - 1),
          );
        }
      }
    }

    // 3. Line Series (EMA, VWAP, BOS/CHoCH, Order Blocks)
    if (range && bars.length > 0) {
      for (const ls of lineSeriesList) {
        if (!ls.opts.visible || ls.points.length < 2) continue;
        ctx.strokeStyle = ls.opts.color;
        ctx.lineWidth = ls.opts.lineWidth;
        setDash(ctx, ls.opts.lineStyle);
        ctx.beginPath();
        let started = false;
        for (const pt of ls.points) {
          const idx = findBarIndexByTime(pt.time);
          if (idx === null) continue;
          const x = logicalToX(idx);
          const y = priceToY(pt.value);
          if (x === null || y === null) continue;
          if (!started) {
            ctx.moveTo(x, y);
            started = true;
          } else {
            ctx.lineTo(x, y);
          }
        }
        ctx.stroke();
      }
      ctx.setLineDash([]);
    }

    // 4. Horizontal Price Lines (Entry, Stop, Target)
    for (const pl of priceLines) {
      const y = priceToY(pl.options.price);
      if (y === null || y < 0 || y > h) continue;
      const sy = Math.round(y) + 0.5;
      ctx.strokeStyle = pl.options.color;
      ctx.lineWidth = pl.options.lineWidth ?? 1;
      setDash(ctx, pl.options.lineStyle ?? LineStyle.Solid);
      ctx.beginPath();
      ctx.moveTo(0, sy);
      ctx.lineTo(w, sy);
      ctx.stroke();
      ctx.setLineDash([]);
      if (pl.options.title) {
        ctx.font = "600 10px system-ui, -apple-system, sans-serif";
        ctx.textAlign = "right";
        ctx.textBaseline = "bottom";
        ctx.fillStyle = pl.options.color;
        ctx.fillText(pl.options.title, w - 6, sy - 3);
      }
    }

    // 5. Series Markers (BOS/CHoCH/OB/Entry/Exit/Signal)
    if (range && markers.length > 0 && bars.length > 0) {
      ctx.font = "600 10px system-ui, -apple-system, sans-serif";
      ctx.textAlign = "center";
      for (const m of markers) {
        const idx = findBarIndexByTime(m.time);
        if (idx === null || idx < range.from - 2 || idx > range.to + 2) continue;
        const b = bars[idx]!;
        const x = logicalToX(idx);
        const yBase =
          m.position === "aboveBar"
            ? priceToY(b.high)
            : m.position === "belowBar"
              ? priceToY(b.low)
              : priceToY((b.high + b.low) / 2);
        if (x === null || yBase === null) continue;
        const r = 3.5 * (m.size ?? 1);
        const y = m.position === "aboveBar" ? yBase - 10 : m.position === "belowBar" ? yBase + 10 : yBase;
        ctx.fillStyle = m.color;
        ctx.beginPath();
        if (m.shape === "circle") {
          ctx.arc(x, y, Math.max(2.5, r * 0.75), 0, Math.PI * 2);
        } else if (m.shape === "square") {
          const s = Math.max(5, r * 1.4);
          ctx.rect(x - s / 2, y - s / 2, s, s);
        } else if (m.shape === "arrowUp") {
          ctx.moveTo(x, y - r);
          ctx.lineTo(x + r, y + r);
          ctx.lineTo(x - r, y + r);
          ctx.closePath();
        } else {
          ctx.moveTo(x, y + r);
          ctx.lineTo(x + r, y - r);
          ctx.lineTo(x - r, y - r);
          ctx.closePath();
        }
        ctx.fill();
        if (m.text) {
          ctx.textBaseline = m.position === "aboveBar" ? "bottom" : "top";
          const ty = m.position === "aboveBar" ? y - r - 2 : y + r + 2;
          ctx.fillText(m.text, x, ty);
        }
      }
    }

    // 6. Live Last Price Line
    const lastBar = bars.at(-1);
    if (candleStyle.priceLineVisible && lastBar) {
      const y = priceToY(lastBar.close);
      if (y !== null && y >= 0 && y <= h) {
        const sy = Math.round(y) + 0.5;
        const c = lastBar.close >= lastBar.open ? candleStyle.wickUpColor : candleStyle.wickDownColor;
        ctx.strokeStyle = c;
        ctx.lineWidth = 1;
        ctx.setLineDash([3, 3]);
        ctx.beginPath();
        ctx.moveTo(0, sy);
        ctx.lineTo(w, sy);
        ctx.stroke();
        ctx.setLineDash([]);
      }
    }

    // 7. Magnetic Crosshair inside plot
    let hoveredBar: CandlePoint | null = null;
    if (hoverX !== null && hoverY !== null && hoverX >= 0 && hoverX <= w && hoverY >= 0 && hoverY <= h) {
      const rawLog = xToLogical(hoverX);
      const snappedIdx = rawLog !== null && bars.length > 0 ? Math.max(0, Math.min(bars.length - 1, Math.round(rawLog))) : null;
      const cx = snappedIdx !== null ? (logicalToX(snappedIdx) ?? hoverX) : hoverX;
      if (snappedIdx !== null) hoveredBar = bars[snappedIdx] ?? null;

      ctx.strokeStyle = opts.textColor;
      ctx.globalAlpha = 0.45;
      ctx.lineWidth = 1;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(Math.round(cx) + 0.5, 0);
      ctx.lineTo(Math.round(cx) + 0.5, h);
      ctx.moveTo(0, Math.round(hoverY) + 0.5);
      ctx.lineTo(w, Math.round(hoverY) + 0.5);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.globalAlpha = 1;
    }

    // 8. Compact OHLC HUD at top-left
    const hudBar = hoveredBar ?? lastBar ?? null;
    if (opts.showOhlcHud && hudBar) {
      const up = hudBar.close >= hudBar.open;
      const delta = hudBar.close - hudBar.open;
      const pct = hudBar.open !== 0 ? (delta / hudBar.open) * 100 : 0;
      const sign = delta >= 0 ? "+" : "";
      const text = `O ${hudBar.open.toFixed(digits)}  H ${hudBar.high.toFixed(digits)}  L ${hudBar.low.toFixed(digits)}  C ${hudBar.close.toFixed(digits)}  (${sign}${delta.toFixed(digits)} / ${sign}${pct.toFixed(2)}%)`;
      ctx.font = "600 11px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      ctx.fillStyle = up ? candleStyle.wickUpColor : candleStyle.wickDownColor;
      ctx.fillText(text, 8, 6);
    }

    ctx.restore();

    // Right-axis badges for price lines, last price, and crosshair
    const drawAxisPill = (y: number, label: string, bg: string, fg = "#ffffff") => {
      if (y < 0 || y > h) return;
      const py = Math.max(9, Math.min(h - 9, y));
      ctx.fillStyle = bg;
      ctx.fillRect(w + 1, Math.round(py - 9), PRICE_AXIS_W - 2, 18);
      ctx.font = "600 11px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.textAlign = "left";
      ctx.textBaseline = "middle";
      ctx.fillStyle = fg;
      ctx.fillText(label, w + 6, py);
    };

    for (const pl of priceLines) {
      if (pl.options.axisLabelVisible === false) continue;
      const y = priceToY(pl.options.price);
      if (y !== null) drawAxisPill(y, pl.options.price.toFixed(digits), pl.options.color);
    }

    if (candleStyle.priceLineVisible && lastBar) {
      const y = priceToY(lastBar.close);
      if (y !== null) {
        const bg = lastBar.close >= lastBar.open ? candleStyle.wickUpColor : candleStyle.wickDownColor;
        drawAxisPill(y, lastBar.close.toFixed(digits), bg);
      }
    }

    if (hoverX !== null && hoverY !== null && hoverX >= 0 && hoverX <= w && hoverY >= 0 && hoverY <= h) {
      const hp = yToPrice(hoverY);
      if (hp !== null) drawAxisPill(hoverY, hp.toFixed(digits), "#30363d", "#f0f6fc");
      if (hoveredBar) {
        const cx = logicalToX(findBarIndexByTime(hoveredBar.time) ?? 0) ?? hoverX;
        const label = formatCrosshairTime(hoveredBar.time);
        const pillW = 94;
        const px = Math.max(2, Math.min(w - pillW - 2, cx - pillW / 2));
        ctx.fillStyle = "#30363d";
        ctx.fillRect(Math.round(px), h + 3, pillW, TIME_AXIS_H - 6);
        ctx.font = "600 10px ui-monospace, SFMono-Regular, Menlo, monospace";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillStyle = "#f0f6fc";
        ctx.fillText(label, px + pillW / 2, h + TIME_AXIS_H / 2);
      }
    }
  }

  // Pointer & wheel interactions
  const onPointerDown = (e: PointerEvent) => {
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    if (x > plotW()) {
      const b = computePriceBounds();
      dragging = { kind: "scale", startY: y, lo: b.lo, hi: b.hi };
    } else if (visibleRange) {
      dragging = { kind: "pan", startX: x, from: visibleRange.from, to: visibleRange.to };
    }
    canvas.setPointerCapture?.(e.pointerId);
  };

  const onPointerMove = (e: PointerEvent) => {
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    hoverX = x;
    hoverY = y;
    if (dragging?.kind === "pan" && visibleRange) {
      const span = dragging.to - dragging.from;
      const dxBars = ((x - dragging.startX) / Math.max(1, plotW())) * span;
      visibleRange = { from: dragging.from - dxBars, to: dragging.to - dxBars };
      notifyRange();
    } else if (dragging?.kind === "scale") {
      const dy = y - dragging.startY;
      const factor = Math.exp(dy * 0.008);
      const mid = (dragging.lo + dragging.hi) / 2;
      const half = Math.max(1e-9, ((dragging.hi - dragging.lo) / 2) * factor);
      manualPriceRange = { lo: mid - half, hi: mid + half };
      notifyRange();
    }
    notifyCrosshair();
    scheduleDraw();
  };

  const onPointerUp = (e: PointerEvent) => {
    if (dragging) {
      dragging = null;
      canvas.releasePointerCapture?.(e.pointerId);
    }
  };

  const onPointerLeave = () => {
    hoverX = null;
    hoverY = null;
    notifyCrosshair();
    scheduleDraw();
  };

  const onWheel = (e: WheelEvent) => {
    if (!visibleRange) return;
    e.preventDefault();
    const r = canvas.getBoundingClientRect();
    const x = Math.max(0, Math.min(plotW(), e.clientX - r.left));
    const ratio = x / Math.max(1, plotW());
    const span = visibleRange.to - visibleRange.from;
    const zoom = Math.exp(e.deltaY * 0.0014);
    const nextSpan = Math.max(MIN_BARS_VISIBLE, Math.min(MAX_BARS_VISIBLE, span * zoom));
    const anchor = visibleRange.from + ratio * span;
    visibleRange = {
      from: anchor - ratio * nextSpan,
      to: anchor + (1 - ratio) * nextSpan,
    };
    notifyRange();
    scheduleDraw();
  };

  const onDoubleClick = (e: MouseEvent) => {
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    if (x > plotW()) {
      manualPriceRange = null;
      notifyRange();
      scheduleDraw();
    } else {
      timeScaleApi.fitContent();
    }
  };

  canvas.addEventListener("pointerdown", onPointerDown);
  canvas.addEventListener("pointermove", onPointerMove);
  canvas.addEventListener("pointerup", onPointerUp);
  canvas.addEventListener("pointercancel", onPointerUp);
  canvas.addEventListener("pointerleave", onPointerLeave);
  canvas.addEventListener("wheel", onWheel, { passive: false });
  canvas.addEventListener("dblclick", onDoubleClick);

  const ro =
    typeof ResizeObserver !== "undefined"
      ? new ResizeObserver((entries) => {
          const entry = entries[0];
          if (!entry) return;
          const nw = Math.max(1, Math.round(entry.contentRect.width));
          const nh = Math.max(1, Math.round(entry.contentRect.height));
          if (nw !== cssW || nh !== cssH) {
            cssW = nw;
            cssH = nh;
            notifySize();
            scheduleDraw();
          }
        })
      : null;
  ro?.observe(container);

  const timeScaleApi: KedgeTimeScale = {
    width: () => plotW(),
    logicalToCoordinate: logicalToX,
    coordinateToLogical: xToLogical,
    getVisibleLogicalRange: () => (visibleRange ? { ...visibleRange } : null),
    setVisibleLogicalRange: (range) => {
      if (range.to <= range.from) return;
      visibleRange = { from: range.from, to: range.to };
      notifyRange();
      scheduleDraw();
    },
    fitContent: () => {
      manualPriceRange = null;
      if (!bars.length) {
        visibleRange = null;
      } else {
        const count = Math.min(bars.length, 160);
        visibleRange = {
          from: Math.max(-1, bars.length - count - 0.5),
          to: bars.length - 1 + opts.rightOffset,
        };
      }
      notifyRange();
      scheduleDraw();
    },
    scrollToRealTime: () => {
      if (!bars.length) return;
      const span = visibleRange ? visibleRange.to - visibleRange.from : Math.min(bars.length, 90) + opts.rightOffset;
      const to = bars.length - 1 + opts.rightOffset;
      visibleRange = { from: to - span, to };
      notifyRange();
      scheduleDraw();
    },
    subscribeVisibleLogicalRangeChange: (fn) => {
      rangeListeners.add(fn);
    },
    subscribeSizeChange: (fn) => {
      sizeListeners.add(fn);
    },
  };

  const candleApi: KedgeCandleSeries = {
    setData: (next) => {
      bars = next.slice();
      rebuildIndex();
      if (!visibleRange && bars.length > 0) {
        timeScaleApi.fitContent();
      } else {
        scheduleDraw();
      }
    },
    update: (bar) => {
      const last = bars.at(-1);
      if (last && last.time === bar.time) {
        bars[bars.length - 1] = bar;
      } else if (!last || bar.time > last.time) {
        bars.push(bar);
        timeToIndex.set(bar.time, bars.length - 1);
      } else {
        const idx = timeToIndex.get(bar.time);
        if (idx !== undefined) bars[idx] = bar;
      }
      scheduleDraw();
    },
    applyOptions: (next) => {
      candleStyle = { ...candleStyle, ...next };
      scheduleDraw();
    },
    setMarkers: (next) => {
      markers = next.slice();
      scheduleDraw();
    },
    createPriceLine: (lineOpts) => {
      const handle: PriceLineHandle = { id: nextPriceLineId++, options: { ...lineOpts } };
      priceLines.push(handle);
      scheduleDraw();
      return handle;
    },
    removePriceLine: (handle) => {
      priceLines = priceLines.filter((p) => p.id !== handle.id);
      scheduleDraw();
    },
    priceToCoordinate: priceToY,
    coordinateToPrice: yToPrice,
  };

  scheduleDraw();

  return {
    candles: () => candleApi,
    addLineSeries: (lineOpts) => {
      const internal: InternalLine = {
        api: {
          setData: (pts) => {
            internal.points = pts.slice();
            scheduleDraw();
          },
          applyOptions: (patch) => {
            internal.opts = { ...internal.opts, ...patch };
            scheduleDraw();
          },
        },
        points: [],
        opts: {
          color: lineOpts?.color ?? "#58a6ff",
          lineWidth: lineOpts?.lineWidth ?? 1.5,
          lineStyle: lineOpts?.lineStyle ?? LineStyle.Solid,
          visible: lineOpts?.visible ?? true,
        },
      };
      lineSeriesList.push(internal);
      return internal.api;
    },
    removeLineSeries: (series) => {
      const idx = lineSeriesList.findIndex((l) => l.api === series);
      if (idx >= 0) {
        lineSeriesList.splice(idx, 1);
        scheduleDraw();
      }
    },
    timeScale: () => timeScaleApi,
    paneHeight: () => plotH(),
    applyOptions: (next) => {
      opts = { ...opts, ...next };
      if (next.precision !== undefined) candleStyle.precision = next.precision;
      scheduleDraw();
    },
    subscribeCrosshairMove: (fn) => {
      crosshairListeners.add(fn);
    },
    remove: () => {
      destroyed = true;
      if (rafId) cancelAnimationFrame(rafId);
      ro?.disconnect();
      canvas.removeEventListener("pointerdown", onPointerDown);
      canvas.removeEventListener("pointermove", onPointerMove);
      canvas.removeEventListener("pointerup", onPointerUp);
      canvas.removeEventListener("pointercancel", onPointerUp);
      canvas.removeEventListener("pointerleave", onPointerLeave);
      canvas.removeEventListener("wheel", onWheel);
      canvas.removeEventListener("dblclick", onDoubleClick);
      rangeListeners.clear();
      sizeListeners.clear();
      crosshairListeners.clear();
      canvas.remove();
    },
  };
}
