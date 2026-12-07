// Mobile-first all-in-one root homepage: online web trading, native mobile &
// desktop apps, structured training, and individual + team/desk capabilities.

import { siteOf } from "../api/types";
import { useEffect, useMemo, useState } from "react";

import type { Hub } from "../api/hub";
import { subscribePublicTicks, type LiveTickFrame, type PaperSymbolQuote } from "../api/paper";
import type { Bar } from "../api/types";
import { liveQuote } from "../api/anonPaper";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { brandUrls } from "../brand/urls";
import { useLoad } from "../ui/ui";
import { DESKTOP_PLATFORMS, detectPlatform, sizeLabel, type PlatformId } from "./getApp";
import "./landing.css";

type HeroSymbol = "XAUUSD" | "BTCUSD" | "ETHUSD" | "EURUSD" | "GBPUSD" | "USDJPY" | "US30" | "NAS100";
type HeroTf = "M5" | "M15" | "H1";

interface HeroSpec {
  symbol: HeroSymbol;
  contractSize: number;
  decimals: number;
  slDefault: number;
}

const HERO_SPECS: readonly HeroSpec[] = [
  { symbol: "XAUUSD", contractSize: 100, decimals: 2, slDefault: 8 },
  { symbol: "BTCUSD", contractSize: 1, decimals: 1, slDefault: 450 },
  { symbol: "ETHUSD", contractSize: 1, decimals: 2, slDefault: 25 },
  { symbol: "EURUSD", contractSize: 100_000, decimals: 5, slDefault: 0.002 },
  { symbol: "GBPUSD", contractSize: 100_000, decimals: 5, slDefault: 0.0025 },
  { symbol: "USDJPY", contractSize: 100_000, decimals: 3, slDefault: 0.25 },
  { symbol: "US30", contractSize: 1, decimals: 1, slDefault: 90 },
  { symbol: "NAS100", contractSize: 1, decimals: 1, slDefault: 45 },
];

const HERO_TF_SEC: Record<HeroTf, number> = {
  M5: 300,
  M15: 900,
  H1: 3600,
};

const HERO_TFS: readonly HeroTf[] = ["M5", "M15", "H1"];
const HERO_BALANCES = [10_000, 50_000, 100_000] as const;
const HERO_LEVERAGES = [30, 100, 500] as const;
const HERO_RISKS = [0.5, 1.0, 2.0] as const;

interface SandboxPos {
  symbol: HeroSymbol;
  side: "buy" | "sell";
  lots: number;
  entry: number;
  sl: number;
  tp: number;
  margin: number;
}

interface SandboxState {
  balance: number;
  leverage: number;
  riskPct: number;
  pos: SandboxPos | null;
}

const SANDBOX_KEY = "gd.hero.sandbox.v2";

function loadSandbox(): SandboxState {
  try {
    const raw = window.localStorage.getItem(SANDBOX_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<SandboxState>;
      return {
        balance: typeof p.balance === "number" && p.balance >= 100 ? p.balance : 100_000,
        leverage: typeof p.leverage === "number" && p.leverage >= 1 ? p.leverage : 100,
        riskPct: typeof p.riskPct === "number" && p.riskPct > 0 ? p.riskPct : 1.0,
        pos: p.pos && typeof p.pos.entry === "number" ? p.pos : null,
      };
    }
  } catch {
    // ignore
  }
  return { balance: 100_000, leverage: 100, riskPct: 1.0, pos: null };
}

/** Dollars one lot makes or loses per 1.0 of price. A yen pair's profit is turned into dollars at `rate`. */
function moneyPerUnit(spec: HeroSpec, rate: number): number {
  return spec.symbol === "USDJPY" ? spec.contractSize / rate : spec.contractSize;
}

function calcMargin(spec: HeroSpec, lots: number, price: number, leverage: number): number {
  return Math.round(((lots * moneyPerUnit(spec, price) * price) / Math.max(1, leverage)) * 100) / 100;
}

function calcPnl(spec: HeroSpec, side: "buy" | "sell", lots: number, entry: number, exit: number): number {
  const diff = side === "buy" ? exit - entry : entry - exit;
  return Math.round(diff * moneyPerUnit(spec, exit) * lots * 100) / 100;
}

function computeEma(values: number[], period: number): number[] {
  if (values.length === 0) return [];
  const k = 2 / (period + 1);
  const out: number[] = [values[0]!];
  for (let i = 1; i < values.length; i++) {
    out.push(values[i]! * k + out[i - 1]! * (1 - k));
  }
  return out;
}

type StageId = "web" | "charts" | "trades" | "rules";

interface ScreenSlide {
  id: Exclude<StageId, "web">;
  label: string;
  src: string;
  alt: string;
  width: number;
  height: number;
  caption: string;
}

const APP_SCREENS: readonly ScreenSlide[] = [
  {
    id: "charts",
    label: "Mobile Charts",
    src: "/screens/chart-zones.webp",
    alt: "Split-screen candlestick charts with Fair Value Gaps, support and resistance zones, and one-tap order bar",
    width: 720,
    height: 1435,
    caption: "Native mobile split-screen charts with FVG zones, structure levels, and one-tap MT5 order entry.",
  },
  {
    id: "trades",
    label: "Open Trades",
    src: "/screens/trades-live.webp",
    alt: "Open Gold and Bitcoin positions with live P&L, Stop-Entry-Target track, and quick action controls",
    width: 720,
    height: 1347,
    caption: "Live positions plotted against exact Stop, Entry, and TP1/TP2/TP3 levels with 1-tap Breakeven and Partial close.",
  },
  {
    id: "rules",
    label: "Trade Rules",
    src: "/screens/rules-builder.webp",
    alt: "Multi-step take-profit and stop-to-breakeven trade management rules editor",
    width: 720,
    height: 1435,
    caption: "Automated partial take-profits, stop-to-entry moves, and layer rules running locally on your device.",
  },
];

const STAGE_TABS: readonly { id: StageId; label: string }[] = [
  { id: "web", label: "Web Terminal" },
  { id: "charts", label: "Mobile Charts" },
  { id: "trades", label: "Open Trades" },
  { id: "rules", label: "Trade Rules" },
];

function downloadAction(
  platform: PlatformId,
  release: { version_name: string; size: number } | null,
  apkHref: string,
) {
  if (platform === "android" && release) {
    const size = sizeLabel(release.size);
    return {
      label: `Download Android (${release.version_name}${size ? ` · ${size}` : ""})`,
      href: apkHref,
      download: true,
    };
  }
  if (platform === "windows" || platform === "macos" || platform === "linux") {
    const labels = {
      windows: "Download Windows & Android",
      macos: "Download macOS & Android",
      linux: "Download Linux & Android",
    } as const;
    return { label: labels[platform], to: `/app?os=${platform}`, download: false };
  }
  return { label: "Download mobile & desktop apps", to: "/app", download: false };
}

function WebTerminalPreview({
  hub,
  externalSymbol,
  onSymbolChange,
}: {
  hub: Hub;
  externalSymbol?: HeroSymbol;
  onSymbolChange?: (s: HeroSymbol) => void;
}) {
  const [symbol, setSymbolState] = useState<HeroSymbol>(externalSymbol ?? "EURUSD");
  useEffect(() => {
    if (externalSymbol && externalSymbol !== symbol) {
      setSymbolState(externalSymbol);
    }
  }, [externalSymbol]);
  const setSymbol = (next: HeroSymbol) => {
    setSymbolState(next);
    onSymbolChange?.(next);
  };
  const [tf, setTf] = useState<HeroTf>("M15");
  const [bars, setBars] = useState<Bar[]>([]);
  const [liveTick, setLiveTick] = useState<{ bid: number; ask: number; at: number; note: string; dir: "up" | "dn" | "flat" } | null>(null);
  const [sandbox, setSandbox] = useState<SandboxState>(() =>
    typeof window !== "undefined" ? loadSandbox() : { balance: 100_000, leverage: 100, riskPct: 1.0, pos: null },
  );
  const [notice, setNotice] = useState<string>("");

  const spec = useMemo(
    () => HERO_SPECS.find((s) => s.symbol === symbol) ?? HERO_SPECS[0]!,
    [symbol],
  );

  useEffect(() => {
    try {
      window.localStorage.setItem(SANDBOX_KEY, JSON.stringify(sandbox));
    } catch {
      // ignore
    }
  }, [sandbox]);

  // Initial historical bars + gentle 60s candle sync; all live price movement runs tick-by-tick over SSE below.
  useEffect(() => {
    let alive = true;
    setLiveTick(null);
    const load = () => {
      void hub
        .publicBars(symbol, tf, 34)
        .then((res) => {
          if (!alive || res.length < 4) return;
          const sorted = [...res].sort((a, b) => a.time - b.time).slice(-34);
          setBars(sorted);
          setLiveTick((t) => (t && Date.now() - t.at > 5 * 60_000 ? null : t));
        })
        .catch(() => {});
    };
    load();
    const id = window.setInterval(load, 60_000);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [hub, symbol, tf]);

  // Real-time tick-by-tick SSE stream (/v1/public/market/ticks) — instantaneous Bid/Ask, forming candle H/L/C, and live SL/TP fills!
  useEffect(() => {
    if (typeof EventSource === "undefined") return;
    const symUp = symbol.toUpperCase();
    const tfSec = HERO_TF_SEC[tf];

    const applyTick = (bPx: number, aPx: number, updatedMs: number, note: string) => {
      const midPx = (bPx + aPx) * 0.5;
      setLiveTick((prev) => {
        const prevMid = prev ? (prev.bid + prev.ask) * 0.5 : midPx;
        const dir = midPx > prevMid ? "up" : midPx < prevMid ? "dn" : prev?.dir ?? "flat";
        return { bid: bPx, ask: aPx, at: updatedMs, note, dir };
      });
      const tsSec = Math.floor(updatedMs / 1000);
      const bucket = Math.floor(tsSec / tfSec) * tfSec;
      setBars((prev) => {
        if (prev.length === 0) return prev;
        const last = prev[prev.length - 1]!;
        if (bucket > last.time) {
          return [...prev.slice(-33), { time: bucket, open: midPx, high: midPx, low: midPx, close: midPx }];
        }
        const nextLast: Bar = {
          ...last,
          high: Math.max(last.high, midPx),
          low: Math.min(last.low, midPx),
          close: midPx,
        };
        return [...prev.slice(0, -1), nextLast];
      });
      // Auto-trigger SL / TP on the live homepage sandbox position tick-by-tick
      setSandbox((cur) => {
        const p = cur.pos;
        if (!p || p.symbol !== symbol) return cur;
        const hitTp = p.side === "buy" ? bPx >= p.tp : aPx <= p.tp;
        const hitSl = p.side === "buy" ? bPx <= p.sl : aPx >= p.sl;
        if (!hitTp && !hitSl) return cur;
        // A stop is filled at the price there is, a target at its own.
        const exitPx = hitTp ? p.tp : p.side === "buy" ? bPx : aPx;
        const pnl = calcPnl(spec, p.side, p.lots, p.entry, exitPx);
        setNotice(`${hitTp ? "TP hit" : "SL hit"}! Closed ${p.symbol} for ${pnl >= 0 ? "+" : ""}$${pnl.toFixed(2)}.`);
        return {
          ...cur,
          balance: Math.max(100, Math.round((cur.balance + pnl) * 100) / 100),
          pos: null,
        };
      });
    };

    const apply = (quotes: PaperSymbolQuote[]) => {
      const q = liveQuote(symUp, quotes);
      if (q) applyTick(q.bid, q.ask, q.updated_ms, q.note);
      else setLiveTick(null);
    };
    const unsub = subscribePublicTicks({
      onSnapshot: apply,
      onTick: (t) => {
        if (t.symbol.toUpperCase() === symUp) apply([{ ...t, contract_size: 0, note: t.note ?? "" }]);
      },
    });
    // A market that closed stops sending: its last quote is not a live one.
    const old = window.setInterval(() => setLiveTick((t) => (t && Date.now() - t.at > 5 * 60_000 ? null : t)), 15_000);
    return () => {
      window.clearInterval(old);
      unsub();
    };
  }, [symbol, tf, spec]);

  const lastBar = bars[bars.length - 1] ?? null;
  const firstBar = bars[0] ?? null;
  const mid = liveTick ? (liveTick.bid + liveTick.ask) * 0.5 : (lastBar?.close ?? 0);
  const bid = liveTick ? liveTick.bid : 0;
  const ask = liveTick ? liveTick.ask : 0;
  const pctMove =
    lastBar && firstBar && firstBar.open > 0
      ? ((mid - firstBar.open) / firstBar.open) * 100
      : 0;

  const activePos = sandbox.pos && sandbox.pos.symbol === symbol ? sandbox.pos : null;
  const floatingPnl =
    activePos && liveTick
      ? calcPnl(
          spec,
          activePos.side,
          activePos.lots,
          activePos.entry,
          activePos.side === "buy" ? bid : ask,
        )
      : 0;
  const equity = Math.round((sandbox.balance + floatingPnl) * 100) / 100;
  const riskCash = equity * (sandbox.riskPct / 100);
  const estLots =
    mid > 0
      ? Math.max(
          0.01,
          Math.min(
            100,
            Math.floor((riskCash / (spec.slDefault * moneyPerUnit(spec, mid))) * 100) / 100,
          ),
        )
      : 0;
  const estMargin = mid > 0 ? calcMargin(spec, estLots, mid, sandbox.leverage) : 0;

  const openSandbox = (side: "buy" | "sell") => {
    if (!liveTick) return;
    const fill = side === "buy" ? ask : bid;
    const margin = calcMargin(spec, estLots, fill, sandbox.leverage);
    if (margin > equity) {
      setNotice(`Need $${margin.toFixed(0)} margin at 1:${sandbox.leverage} — raise leverage or balance.`);
      return;
    }
    const sl = side === "buy" ? fill - spec.slDefault : fill + spec.slDefault;
    const tp = side === "buy" ? fill + spec.slDefault * 2 : fill - spec.slDefault * 2;
    setSandbox((cur) => ({
      ...cur,
      pos: { symbol, side, lots: estLots, entry: fill, sl, tp, margin },
    }));
    setNotice(
      `Opened demo ${side.toUpperCase()} ${estLots.toFixed(2)} ${symbol} @ ${fill.toFixed(spec.decimals)} (1:2 R:R)`,
    );
  };

  const closeSandbox = () => {
    if (!activePos || !liveTick) return;
    const exitPx = activePos.side === "buy" ? bid : ask;
    const pnl = calcPnl(spec, activePos.side, activePos.lots, activePos.entry, exitPx);
    setSandbox((cur) => ({
      ...cur,
      balance: Math.max(100, Math.round((cur.balance + pnl) * 100) / 100),
      pos: null,
    }));
    setNotice(`Closed ${activePos.symbol} for ${pnl >= 0 ? "+" : ""}$${pnl.toFixed(2)}.`);
  };

  const moveBeSandbox = () => {
    if (!activePos) return;
    setSandbox((cur) =>
      cur.pos ? { ...cur, pos: { ...cur.pos, sl: cur.pos.entry } } : cur,
    );
    setNotice("Stop Loss moved to Breakeven.");
  };

  // Compute chart geometry from real live bars
  const chartGeom = useMemo(() => {
    if (bars.length < 2) return null;
    let hi = Math.max(...bars.map((b) => b.high));
    let lo = Math.min(...bars.map((b) => b.low));
    if (activePos) {
      hi = Math.max(hi, activePos.tp, activePos.entry, activePos.sl);
      lo = Math.min(lo, activePos.tp, activePos.entry, activePos.sl);
    }
    const pad = (hi - lo) * 0.08;
    const maxP = hi + pad;
    const minP = lo - pad;
    const span = Math.max(maxP - minP, 1e-6);
    const topY = 14;
    const botY = 194;
    const yOf = (p: number) => topY + ((maxP - p) / span) * (botY - topY);
    const leftX = 12;
    const rightX = 356;
    const step = (rightX - leftX) / Math.max(bars.length, 1);
    const bodyW = Math.max(3, Math.min(8, step * 0.65));
    const ema = computeEma(bars.map((b) => b.close), 14);
    const emaPts = ema
      .map((v, i) => `${(leftX + i * step + step * 0.5).toFixed(1)},${yOf(v).toFixed(1)}`)
      .join(" ");
    const pdh = Math.max(...bars.map((b) => b.high));
    const pdl = Math.min(...bars.map((b) => b.low));
    return { bars, maxP, minP, yOf, leftX, rightX, step, bodyW, emaPts, pdh, pdl };
  }, [bars, activePos]);

  return (
    <div
      className="web-stage-frame"
      aria-label="Live interactive web trading terminal preview with real market data and anonymous demo trading"
    >
      <div className="web-stage-bar">
        <div className="web-stage-dots" aria-hidden="true">
          <span />
          <span />
          <span />
        </div>
        <div className="web-stage-syms" role="group" aria-label="Symbol">
          {HERO_SPECS.map((s) => (
            <button
              key={s.symbol}
              type="button"
              className={symbol === s.symbol ? "web-stage-chip is-on" : "web-stage-chip"}
              onClick={() => setSymbol(s.symbol)}
            >
              {s.symbol}
            </button>
          ))}
        </div>
        <div className="web-stage-tf-group" role="group" aria-label="Timeframe">
          {HERO_TFS.map((t) => (
            <button
              key={t}
              type="button"
              className={tf === t ? "web-stage-chip is-on" : "web-stage-chip"}
              onClick={() => setTf(t)}
            >
              {t}
            </button>
          ))}
        </div>
        <span className={liveTick ? "web-stage-pill is-live" : "web-stage-pill"} title={liveTick?.note || undefined}>
          {liveTick ? (liveTick.dir === "dn" ? "● LIVE ▼" : "● LIVE ▲") : "NO LIVE PRICE"}
        </span>
      </div>

      <div className="web-stage-body">
        <div className="web-stage-chart">
          <div className="web-stage-hud">
            {lastBar ? (
              <>
                <span>O {lastBar.open.toFixed(spec.decimals)}</span>
                <span>H {lastBar.high.toFixed(spec.decimals)}</span>
                <span>L {lastBar.low.toFixed(spec.decimals)}</span>
                <span className={pctMove >= 0 ? "web-hud-up" : "web-hud-dn"}>
                  C {lastBar.close.toFixed(spec.decimals)} ({pctMove >= 0 ? "+" : ""}
                  {pctMove.toFixed(2)}%)
                </span>
              </>
            ) : (
              <span>Loading {symbol} {tf} candles…</span>
            )}
            <Link className="web-hud-expand" to="/chart">
              Full Terminal ↗
            </Link>
          </div>

          <svg viewBox="0 0 420 210" className="web-stage-svg" role="img" aria-label={`${symbol} ${tf} live chart`}>
            {[32, 78, 124, 170].map((y) => (
              <line key={y} x1="0" y1={y} x2="364" y2={y} className="wsvg-grid" />
            ))}
            {chartGeom ? (
              <>
                <line
                  x1="0"
                  y1={chartGeom.yOf(chartGeom.pdh)}
                  x2="364"
                  y2={chartGeom.yOf(chartGeom.pdh)}
                  className="wsvg-pdh"
                />
                <line
                  x1="0"
                  y1={chartGeom.yOf(chartGeom.pdl)}
                  x2="364"
                  y2={chartGeom.yOf(chartGeom.pdl)}
                  className="wsvg-pdl"
                />
                <polyline fill="none" className="wsvg-ema" points={chartGeom.emaPts} />
                {chartGeom.bars.map((b, idx) => {
                  const cx = chartGeom.leftX + idx * chartGeom.step + chartGeom.step * 0.5;
                  const up = b.close >= b.open;
                  const yHi = chartGeom.yOf(b.high);
                  const yLo = chartGeom.yOf(b.low);
                  const yO = chartGeom.yOf(b.open);
                  const yC = chartGeom.yOf(b.close);
                  return (
                    <g key={b.time}>
                      <line
                        x1={cx}
                        y1={yHi}
                        x2={cx}
                        y2={yLo}
                        className={up ? "wsvg-wick-up" : "wsvg-wick-dn"}
                      />
                      <rect
                        x={cx - chartGeom.bodyW * 0.5}
                        y={Math.min(yO, yC)}
                        width={chartGeom.bodyW}
                        height={Math.max(2, Math.abs(yC - yO))}
                        rx="1"
                        className={up ? "wsvg-bar-up" : "wsvg-bar-dn"}
                      />
                    </g>
                  );
                })}
                {activePos && (
                  <>
                    <line
                      x1="0"
                      y1={chartGeom.yOf(activePos.tp)}
                      x2="364"
                      y2={chartGeom.yOf(activePos.tp)}
                      className="wsvg-tp"
                    />
                    <line
                      x1="0"
                      y1={chartGeom.yOf(activePos.entry)}
                      x2="364"
                      y2={chartGeom.yOf(activePos.entry)}
                      className="wsvg-entry"
                    />
                    <line
                      x1="0"
                      y1={chartGeom.yOf(activePos.sl)}
                      x2="364"
                      y2={chartGeom.yOf(activePos.sl)}
                      className="wsvg-sl"
                    />
                  </>
                )}
                <line
                  x1="0"
                  y1={chartGeom.yOf(mid)}
                  x2="364"
                  y2={chartGeom.yOf(mid)}
                  className="wsvg-last"
                />
                <rect x="366" y={chartGeom.yOf(mid) - 8} width="52" height="16" rx="3" className="wsvg-tag-bg" />
                <text x="369" y={chartGeom.yOf(mid) + 3} className="wsvg-tag-txt">
                  {mid.toFixed(spec.decimals > 2 ? 3 : spec.decimals)}
                </text>
                {[0.15, 0.42, 0.68, 0.92].map((frac) => {
                  const p = chartGeom.maxP - (chartGeom.maxP - chartGeom.minP) * frac;
                  const y = chartGeom.yOf(p);
                  return (
                    <text key={frac} x="369" y={y + 3} className="wsvg-axis">
                      {p.toFixed(spec.decimals > 2 ? 3 : spec.decimals)}
                    </text>
                  );
                })}
              </>
            ) : (
              <text x="125" y="108" className="wsvg-axis">
                Loading candles…
              </text>
            )}
          </svg>
        </div>

        <div className="web-stage-controls">
          <div className="web-sandbox-row">
            <span className="web-sandbox-lbl">
              Demo <strong>${equity.toLocaleString(undefined, { maximumFractionDigits: 0 })}</strong>
            </span>
            <div className="web-sandbox-pills">
              {HERO_BALANCES.map((b) => (
                <button
                  key={b}
                  type="button"
                  className={sandbox.balance === b && !activePos ? "web-stage-chip is-on" : "web-stage-chip"}
                  onClick={() => setSandbox((cur) => ({ ...cur, balance: b }))}
                >
                  ${b / 1000}k
                </button>
              ))}
              {HERO_LEVERAGES.map((l) => (
                <button
                  key={l}
                  type="button"
                  className={sandbox.leverage === l ? "web-stage-chip is-on" : "web-stage-chip"}
                  onClick={() => setSandbox((cur) => ({ ...cur, leverage: l }))}
                >
                  1:{l}
                </button>
              ))}
              {HERO_RISKS.map((r) => (
                <button
                  key={r}
                  type="button"
                  className={sandbox.riskPct === r ? "web-stage-chip is-on" : "web-stage-chip"}
                  onClick={() => setSandbox((cur) => ({ ...cur, riskPct: r }))}
                >
                  {r}%
                </button>
              ))}
            </div>
          </div>
        </div>

        <div className="web-stage-ticket">
          {activePos ? (
            <div className="web-sandbox-pos">
              <span>
                <strong>
                  {activePos.side.toUpperCase()} {activePos.lots.toFixed(2)} {activePos.symbol}
                </strong>{" "}
                @ {activePos.entry.toFixed(spec.decimals)} · Margin ${activePos.margin.toFixed(0)} ·{" "}
                <strong className={floatingPnl >= 0 ? "web-hud-up" : "web-hud-dn"}>
                  {liveTick ? `${floatingPnl >= 0 ? "+" : ""}$${floatingPnl.toFixed(2)}` : "no live price"}
                </strong>
              </span>
              <div className="web-ticket-quotes">
                <button type="button" className="web-stage-chip" onClick={moveBeSandbox}>
                  BE
                </button>
                <button type="button" className="web-q-sell" onClick={closeSandbox}>
                  Close
                </button>
              </div>
            </div>
          ) : (
            <>
              <div className="web-ticket-quotes">
                <button
                  type="button"
                  className="web-q-sell"
                  disabled={mid <= 0}
                  onClick={() => openSandbox("sell")}
                >
                  <span>SELL</span>
                  <strong>{bid > 0 ? bid.toFixed(spec.decimals) : "—"}</strong>
                </button>
                <button
                  type="button"
                  className="web-q-buy"
                  disabled={mid <= 0}
                  onClick={() => openSandbox("buy")}
                >
                  <span>BUY</span>
                  <strong>{ask > 0 ? ask.toFixed(spec.decimals) : "—"}</strong>
                </button>
              </div>
              <div className="web-ticket-meta">
                <span>
                  {estLots.toFixed(2)} lot · Margin ${estMargin.toFixed(0)} @ 1:{sandbox.leverage}
                </span>
                <span>Risk ${(mid > 0 ? estLots * spec.slDefault * moneyPerUnit(spec, mid) : 0).toFixed(2)} · Auto 1:2 R:R</span>
              </div>
            </>
          )}
        </div>
        {liveTick?.note && <div className="web-sandbox-note">{symbol}: {liveTick.note}</div>}
        {notice && <div className="web-sandbox-note">{notice}</div>}
      </div>
    </div>
  );
}

const COMPARE_ROWS = [
  {
    feature: "Free Live Practice Account (No Sign-Up, Never Expires)",
    ours: "Instant anonymous demo on real prices",
    mt: "Needs a broker demo account",
    tv: "Needs an account",
  },
  {
    feature: "Charts, Live Orders & Pro Market Tools in One Place",
    ours: "Everything in one clean app",
    mt: "Dated layout, missing modern chart tools",
    tv: "Juggling separate chart + broker apps",
  },
  {
    feature: "1-Tap Risk Sizing & Automatic Drawdown Protection",
    ours: "Built in across phone, web & desktop",
    mt: "Requires paid add-ons",
    tv: "Manual lot-size math every trade",
  },
  {
    feature: "Structured Step-by-Step Training & Replay Practice",
    ours: "Guided tracks, audio lessons & replay",
    mt: "No training included",
    tv: "Random unverified community posts",
  },
  {
    feature: "Privacy & Broker Security",
    ours: "Passwords stay on your device, 1-tap opt-out",
    mt: "Tied to one broker server",
    tv: "Cloud-stored broker links",
  },
] as const;

const FAQ_ITEMS: readonly { only?: "signal_free" | "training"; q: string; a: string }[] = [
  {
    q: "Do I need an account or broker to try {brand}?",
    a: "No. Both the Live Charts (/chart) and Paper Practice Desk (/paper) work completely anonymously with zero email, zero personal details, and real live prices. Sign in only when you want to sync across devices or connect a broker.",
  },
  {
    only: "signal_free",
    q: "Are there pre-loaded signal groups or spam inside the app?",
    a: "No. {brand} is a clean, independent trading platform with zero pre-configured signal channels. You focus purely on learning, practising, and executing your own plan.",
  },
  {
    q: "What devices can I use {brand} on?",
    a: "Use it instantly in any mobile or desktop browser (feels just like the app on your phone), or install the {brand} app.",
  },
  {
    only: "training",
    q: "How does the Training Academy connect to the Practice & Live Desk?",
    a: "Start with the Risk & Vulnerability check on the training site, work through the structured tracks with Read or Audio Listen mode, practise on historical chart replays, and let your trade journal highlight exactly what to improve next.",
  },
] as const;

export function LandingPage() {
  const { hub, brand } = useApp();
  const site = siteOf(brand);
  const [release] = useLoad(() => hub.latestApp(site.app), [hub, site.app]);
  const [activeStage, setActiveStage] = useState<StageId>("web");
  const [heroSymbol, setHeroSymbol] = useState<HeroSymbol>("EURUSD");
  const [ticker, setTicker] = useState<
    Record<string, { price: number; at: number; note: string; dir: "up" | "dn" | "flat" }>
  >({});
  const platform = detectPlatform(typeof navigator === "undefined" ? "" : navigator.userAgent);
  const publicBrandName = site.name;
  const publicApkHref = `/v1/app/${site.app}/app.apk`;

  useEffect(() => {
    document.title = `${publicBrandName} · Free Live Trading Demo, Charts${site.training ? " & Training" : ""}`;
  }, [publicBrandName, site.training]);

  // Live multi-asset ticker strip powered by free /v1/public/market/ticks SSE stream
  useEffect(() => {
    const unsub = subscribePublicTicks({
      onSnapshot: (syms: PaperSymbolQuote[]) => {
        const next: Record<string, { price: number; at: number; note: string; dir: "up" | "dn" | "flat" }> = {};
        for (const s of syms) {
          next[s.symbol] = { price: s.price, at: s.updated_ms, note: s.note, dir: "flat" };
        }
        setTicker(next);
      },
      onTick: (t: LiveTickFrame) => {
        setTicker((prev) => {
          const oldPx = prev[t.symbol]?.price ?? t.price;
          const dir = t.price > oldPx ? "up" : t.price < oldPx ? "dn" : prev[t.symbol]?.dir ?? "flat";
          return { ...prev, [t.symbol]: { price: t.price, at: t.updated_ms, note: t.note ?? "", dir } };
        });
      },
    });
    return unsub;
  }, []);

  const liveRelease = release.state === "ready" ? release.value : null;
  const cta = downloadAction(platform, liveRelease, publicApkHref);
  const apkSize = liveRelease ? sizeLabel(liveRelease.size) : null;
  const currentAppSlide = APP_SCREENS.find((s) => s.id === activeStage) ?? APP_SCREENS[0]!;
  const urls = brandUrls();
  const liveHost = urls.trading.replace(/^https?:\/\/|\/$/g, "");
  const trainHost = urls.training.replace(/^https?:\/\/|\/$/g, "");

  return (
    <div className="lp-shell">
      {/* 1. Live Multi-Asset Tick-by-Tick Ticker Strip (TradingView style, tap to switch chart) */}
      <div className="lp-ticker" role="region" aria-label="Live multi-asset market prices">
        {HERO_SPECS.map((sp) => {
          const q = ticker[sp.symbol];
          const isLive = !!q && q.price > 0 && Date.now() - q.at <= 5 * 60_000;
          const pxStr = isLive ? q.price.toFixed(sp.decimals) : "—";
          return (
            <button
              key={sp.symbol}
              type="button"
              className={heroSymbol === sp.symbol ? "lp-tick-pill is-active" : "lp-tick-pill"}
              title={q?.note || undefined}
              onClick={() => {
                setHeroSymbol(sp.symbol);
                setActiveStage("web");
              }}
            >
              <span className={isLive ? "lp-tick-dot" : "lp-tick-dot is-ref"} aria-hidden="true" />
              <span className="lp-tick-sym">{sp.symbol}</span>
              <span
                className={
                  q?.dir === "up"
                    ? "lp-tick-px is-up"
                    : q?.dir === "dn"
                      ? "lp-tick-px is-dn"
                      : "lp-tick-px"
                }
              >
                {pxStr}
              </span>
            </button>
          );
        })}
      </div>

      {/* 2. Mobile-First Hero + Clear Dual-System Gateway (Live Trading vs Training Academy) */}
      <section className="lp-hero" aria-labelledby="landing-title">
        <span className="lp-eyebrow">{publicBrandName} · {site.training ? "Learn & trade" : "Charts & trading"} · Free to start</span>
        <h1 id="landing-title" className="lp-headline">
          {site.training ? "Learn with structure. Trade with discipline." : "Trade with discipline."}
        </h1>
        <p className="lp-subhead">
          Open free live charts and practise without signing up
          {site.training ? ", or build real risk habits in our step-by-step training first." : "."}
        </p>
        <div className="lp-trust-row">
          <span className="lp-trust-chip">Real Live Prices</span>
          <span className="lp-trust-chip">Free Anonymous Demo · Never Expires</span>
          {site.signal_free && <span className="lp-trust-chip">No Pre-Loaded Signals</span>}
          <span className="lp-trust-chip">Phone · Web · Desktop</span>
        </div>

        <div className="lp-gateway-grid">
          <article className="lp-sys-card is-live">
            <div className="lp-sys-head">
              <span className="lp-sys-badge">01 · Live Trading &amp; Demo</span>
              <span className="lp-sys-domain">{liveHost}</span>
            </div>
            <h2>Live Charts &amp; Free Practice Desk</h2>
            <p className="lp-sys-desc">
              Practise on gold, silver, forex, indices and crypto with live prices, 1-tap risk sizing,
              custom indicators, and a free anonymous demo account that never expires.
            </p>
            <ul className="lp-sys-points">
              <li>Instant $10k–$100k anonymous demo with custom leverage &amp; drawdown rules</li>
              <li>Drag Stop Loss &amp; Take Profit right on the chart, move to Breakeven in 1 tap</li>
              <li>Connect your own broker only when you are ready — works on phone &amp; desktop</li>
            </ul>
            <div className="lp-sys-actions">
              <Link className="button primary" to="/chart">
                Open Live Charts
              </Link>
              <Link className="button" to="/paper">
                Free Paper Desk
              </Link>
            </div>
          </article>

          {site.training && (
          <article className="lp-sys-card is-training">
            <div className="lp-sys-head">
              <span className="lp-sys-badge">02 · Training Academy</span>
              <span className="lp-sys-domain">{trainHost}</span>
            </div>
            <h2>Step-by-Step Trading Academy</h2>
            <p className="lp-sys-desc">
              Start with our honest Risk &amp; Readiness check, learn at your own pace with Read or
              Audio Listen lessons, and drill setups on historical market replays.
            </p>
            <ul className="lp-sys-points">
              <li>9 structured tracks + interactive chart drills &amp; bar-by-bar replay practice</li>
              <li>Free Position Size Calculator, Risk-of-Ruin Simulator &amp; Market Session Clock</li>
              <li>Personalised Journal Coach shows which habits are costing you money</li>
            </ul>
            <div className="lp-sys-actions">
              <a className="button primary" href={urls.training} target="_blank" rel="noreferrer">
                Start Free Training ↗
              </a>
              <Link className="button" to="/training/tools">
                Free Calculators
              </Link>
            </div>
          </article>
          )}
        </div>
      </section>

      {/* 3. Interactive Live Tick-by-Tick Sandbox + App Preview */}
      <section className="lp-stage-section" aria-label="Interactive live sandbox">
        <div className="lp-section-head">
          <div>
            <h2>Try a live practice trade right now — zero sign-up.</h2>
            <p>
              Tap any market at the top, pick your demo balance and leverage, and place a live
              practice Buy or Sell below — or preview the mobile app screens.
            </p>
          </div>
          <Link className="button" to="/paper">
            Open Full Paper Desk →
          </Link>
        </div>

        <div className="stage-shell" aria-label="Interactive platform preview">
          <div className="stage-tabs stage-tabs-4" role="tablist" aria-label="Platform views">
            {STAGE_TABS.map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={activeStage === t.id}
                className={activeStage === t.id ? "stage-tab is-active" : "stage-tab"}
                onClick={() => setActiveStage(t.id)}
              >
                {t.label}
              </button>
            ))}
          </div>
          {activeStage === "web" ? (
            <WebTerminalPreview
              hub={hub}
              externalSymbol={heroSymbol}
              onSymbolChange={setHeroSymbol}
            />
          ) : (
            <>
              <div className="stage-viewport">
                <figure className="phone-frame stage-primary">
                  <img
                    src={currentAppSlide.src}
                    alt={currentAppSlide.alt}
                    width={currentAppSlide.width}
                    height={currentAppSlide.height}
                    loading="lazy"
                  />
                </figure>
                <figure className="phone-frame stage-secondary" aria-hidden="true">
                  <img
                    src={
                      activeStage === "charts"
                        ? "/screens/chart-order.webp"
                        : "/screens/chart-zones.webp"
                    }
                    alt=""
                    width={720}
                    height={1435}
                    loading="lazy"
                  />
                </figure>
              </div>
              <p className="stage-caption">{currentAppSlide.caption}</p>
            </>
          )}
        </div>
      </section>

      {/* 4. Competitor Comparison Matrix */}
      <section className="lp-stage-section" aria-labelledby="compare-title">
        <div className="lp-section-head">
          <div>
            <h2 id="compare-title">Everything you need in one place — without the clutter.</h2>
            <p>Why traders switch from dated broker terminals and juggling multiple paid apps.</p>
          </div>
        </div>
        <div className="lp-compare-wrap">
          <table className="lp-compare-table">
            <thead>
              <tr>
                <th>What you get</th>
                <th className="is-ours">{publicBrandName}</th>
                <th>Old Broker Apps</th>
                <th>Separate Chart + Broker</th>
              </tr>
            </thead>
            <tbody>
              {COMPARE_ROWS.map((row) => (
                <tr key={row.feature}>
                  <td>{row.feature}</td>
                  <td className="is-ours">
                    <span className="lp-yes">✓</span> {row.ours}
                  </td>
                  <td className="lp-no">{row.mt}</td>
                  <td className="lp-no">{row.tv}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      {/* 5. App Downloads Strip */}
      <section className="lp-stage-section" aria-labelledby="downloads-title">
        <div className="lp-section-head">
          <div>
            <h2 id="downloads-title">Get the {publicBrandName} app on every device.</h2>
            <p>
              {site.package
                ? "Install it on Android, or open it in its own window on Windows, macOS or Linux."
                : "Install it on Android, or use it in your browser."}
            </p>
          </div>
          {cta.download && cta.href ? (
            <a className="button primary" href={cta.href} download>
              {cta.label}
            </a>
          ) : (
            <Link className="button primary" to={cta.to ?? "/app"}>
              {cta.label}
            </Link>
          )}
        </div>
        <div className="lp-apps-grid">
          <div className={platform === "android" ? "lp-app-tile is-primary" : "lp-app-tile"}>
            <div>
              <h3>Android App</h3>
              <p>
                {liveRelease
                  ? `v${liveRelease.version_name}${apkSize ? ` · ${apkSize}` : ""}`
                  : "Direct download · Automatic updates"}
              </p>
            </div>
            <Link className="button primary" to="/app">
              Download
            </Link>
          </div>
          {DESKTOP_PLATFORMS.map((desk) => (
            <div
              key={desk.id}
              className={platform === desk.id ? "lp-app-tile is-primary" : "lp-app-tile"}
            >
              <div>
                <h3>{desk.name}</h3>
                <p>{desk.shortBenefit.replaceAll("{brand}", publicBrandName)}</p>
              </div>
              <Link className="button" to={`/app?os=${desk.id}`}>
                Install
              </Link>
            </div>
          ))}
        </div>
      </section>

      {site.partners && (
        <section className="lp-stage-section" aria-labelledby="partners-title">
          <div className="lp-section-head">
            <div>
              <h2 id="partners-title">Run it under your own brand.</h2>
              <p>Your name, logo and colour on the whole platform, hosted and kept up to date for you. Know someone who should have one? <Link to="/affiliates">Partners earn commission.</Link></p>
            </div>
            <Link className="button" to="/partners">
              See plans and prices
            </Link>
          </div>
        </section>
      )}

      {/* 6. Compact Collapsible FAQ Accordion */}
      <section id="faq" className="lp-stage-section" aria-labelledby="faq-title">
        <div className="lp-section-head">
          <div>
            <h2 id="faq-title">Quick answers</h2>
            <p>Everything you need to know before getting started with {publicBrandName}.</p>
          </div>
          <Link className="button" to="/terms">
            Terms &amp; Privacy
          </Link>
        </div>
        <div className="lp-faq-list">
          {FAQ_ITEMS.filter((item) => !item.only || site[item.only]).map((item, idx) => (
            <details key={item.q} className="lp-faq-item" open={idx === 0}>
              <summary>{item.q.replaceAll("{brand}", site.name)}</summary>
              <p>{item.a.replaceAll("{brand}", site.name)}</p>
            </details>
          ))}
        </div>
      </section>
    </div>
  );
}
