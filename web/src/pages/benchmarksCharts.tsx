// Responsive, interactive SVG chart components for Talyon-TradeBench v1.4.
// Built with zero external charting bloat, strict CSP compliance, light/dark token support,
// and tap/hover inspection that works cleanly on both 375px mobile and 1440px desktop.

import { useState } from "react";

export type FamilyKind = "talyon" | "claude" | "gemini" | "open" | "baseline";

export function classifyFamily(name: string, rawFamily?: string): FamilyKind {
  const s = `${name} ${rawFamily ?? ""}`.toLowerCase();
  if (s.includes("baseline") || s.includes("always_") || s.includes("always ") || s.includes("ema20") || s.includes("ema-20") || s.includes("rsi14") || s.includes("rsi-14") || s.includes("histgbdt") || s.includes("logistic") || s.includes("random_50")) {
    return "baseline";
  }
  if (s.includes("talyon") || s.includes("nexus") || s.includes("tradelm") || s.includes("dory")) return "talyon";
  if (s.includes("claude") || s.includes("anthropic")) return "claude";
  if (s.includes("gemini") || s.includes("orchestrator")) return "gemini";
  if (s.includes("qwen") || s.includes("open-weight") || s.includes("local_llm")) return "open";
  return "baseline";
}

export function familyColor(kind: FamilyKind): string {
  if (kind === "talyon") return "#d9a441";
  if (kind === "claude") return "#e07a5f";
  if (kind === "gemini") return "#3b82f6";
  if (kind === "open") return "#a855f7";
  return "#64748b";
}

export function shortModelName(name: string): string {
  return name
    .replace("Talyon Owned Stack v9.2 (Pre-2024 Purged Standalone + End-to-End TradeLM)", "Talyon v9.2 (Pre-24 Purged)")
    .replace("Talyon Owned Stack v9.2 (Blind Standalone Edge + TradeLM v9.2)", "Talyon v9.2 Stack")
    .replace("Talyon Standalone Edge v9.2 (5.5K Blind Purged WF)", "Talyon 5.5K (Purged WF)")
    .replace("Talyon Standalone Edge v9.2 (Blind Pack, thr=0.36)", "Talyon v9.2 (Blind Pack)")
    .replace("Talyon Edge v9.2 (pre-2024 weights)", "Talyon Edge v9.2 (Pre-24)")
    .replace("Talyon Dory v10 (network + trees)", "Dory v10 (Net+Trees)")
    .replace("Talyon Dory v10 (network only)", "Dory v10 (Net Only)")
    .replace("Talyon v9 Pooled Master RL (650K Non-Blind 50f+Ticker Ref)", "Talyon v9 RL (Non-Blind)")
    .replace("Talyon v9 Master RL (650K Non-Blind Ref)", "Talyon v9 RL (Non-Blind)")
    .replace("Talyon v9 Distilled Nano (Non-Blind Ref)", "Talyon v9 Nano (Non-Blind)")
    .replace("Talyon Nexus-Nano v8 (Non-Blind Ref)", "Talyon v8 Nano (Non-Blind)")
    .replace("Talyon v9 Pooled Master RL (Strict OOS)", "Talyon v9 Master RL")
    .replace("Talyon v9 Pooled Master RL", "Talyon v9 Master RL")
    .replace("Baseline: ALWAYS_BUY + HOLD", "Always BUY + Hold")
    .replace("Baseline: ALWAYS_SELL + EXIT_NOW", "Always SELL + Exit")
    .replace("Baseline: ALWAYS_WAIT + PARTIAL", "Always WAIT")
    .replace("Talyon v9 Distilled Nano (Strict OOS)", "Talyon v9 Nano")
    .replace("Talyon Nexus-Nano v8 (Strict OOS)", "Talyon v8 Nano")
    .replace("Talyon Standalone Edge (thr=0.36)", "Talyon Standalone")
    .replace("Talyon_distilled_standalone", "Talyon Standalone")
    .replace("Talyon_master_rl", "Talyon Master RL")
    .replace("Talyon_master_raw", "Talyon Master Raw")
    .replace("Talyon_meta_gated", "Talyon Meta-Gated")
    .replace("Talyon_Standalone_Edge", "Talyon Standalone")
    .replace("HistGBDT_LightGBM_16f_OOS", "HistGBDT (16f)")
    .replace("Logistic_16f_OOS", "Logistic (16f)")
    .replace("Always_BUY_BuyAndHold", "Always BUY")
    .replace("Always_SELL", "Always SELL")
    .replace("Always_WAIT", "Always WAIT")
    .replace("EMA20_Trend", "EMA-20 Trend")
    .replace("RSI14_MeanRev", "RSI-14 MeanRev")
    .replace("Random_50_50_Mean20", "Random 50/50")
    .replace("Baseline: Always BUY (Buy & Hold)", "Always BUY")
    .replace("Baseline: Classical RSI-14 MeanRev", "RSI-14 MeanRev")
    .replace("Baseline: Classical EMA-20 Trend", "EMA-20 Trend")
    .replace("Baseline: Always SELL", "Always SELL")
    .replace("Baseline: Always WAIT", "Always WAIT")
    .replace("Baseline: Always BUY", "Always BUY")
    .replace("Qwen3 4B (Local Open-Weight)", "Qwen3 4B (Local)")
    .replace("Anthropic ", "")
    .replace(" (6-Yr Blind)", "")
    .replace("Google ", "");
}

/* 1. Track 3A Blind Entry 1x Net R vs Prompt-Cached Cost ("The Golden Zone") */
export interface GoldenPoint {
  name: string;
  shortName: string;
  family: FamilyKind;
  cost50k: number;
  netR: number;
  quant: number;
  agentic: number;
  entry1x: number;
  ms: number;
  costLabel: string;
}

export function GoldenZoneChart({
  points,
  alwaysBuyR = 18.1,
}: {
  points: GoldenPoint[];
  alwaysBuyR?: number;
}) {
  const [selected, setSelected] = useState<number>(0);
  const W = 560;
  const H = 296;
  const pl = 52;
  const pr = 22;
  const pt = 24;
  const pb = 42;

  const minC = 0.04;
  const maxC = 160;
  const minVal = Math.min(-15, ...points.map((p) => p.netR)) - 2;
  const maxVal = Math.max(15, ...points.map((p) => p.netR)) + 2;
  const minR = Math.floor(minVal / 5) * 5;
  const maxR = Math.ceil(maxVal / 5) * 5;

  const xMap = (c: number) => {
    const clamped = Math.max(minC, Math.min(maxC, c));
    return pl + ((Math.log10(clamped) - Math.log10(minC)) / (Math.log10(maxC) - Math.log10(minC))) * (W - pl - pr);
  };
  const yMap = (r: number) => H - pb - ((Math.max(minR, Math.min(maxR, r)) - minR) / Math.max(1, maxR - minR)) * (H - pt - pb);

  const gzX1 = xMap(0.045);
  const gzX2 = xMap(2.5);
  const gzY1 = yMap(maxR - 1);
  const gzY2 = yMap(0);
  const buyInRange = alwaysBuyR >= minR && alwaysBuyR <= maxR;
  const buyY = yMap(alwaysBuyR);

  const ticks: number[] = [];
  for (let v = minR; v <= maxR; v += 5) ticks.push(v);

  const active = points[selected] ?? points[0];

  return (
    <div className="tb-chart-card">
      <div className="tb-chart-head">
        <div>
          <div className="tb-chart-title">Track 3A Blind Entry 1× Net R vs. Cached Cost (v1.4)</div>
          <div className="tb-chart-sub">
            Strictly pre-2024 purged models on 120 blind entries (unmixed from exits/traps) vs. 75% prompt-cached cost per 50k scans. Always BUY drift: {alwaysBuyR >= 0 ? "+" : ""}{alwaysBuyR.toFixed(2)}R.
          </div>
        </div>
      </div>
      <div className="tb-chart-svg-wrap">
        <svg className="tb-chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Track 3A blind entry net R vs cached cost scatter chart">
          <rect
            x={gzX1}
            y={gzY1}
            width={gzX2 - gzX1}
            height={gzY2 - gzY1}
            rx={10}
            fill="rgba(16, 185, 129, 0.11)"
            stroke="rgba(16, 185, 129, 0.48)"
            strokeDasharray="5 4"
          />
          <text x={gzX1 + 10} y={gzY1 + 16} fill="var(--good)" fontSize="10" fontWeight="700" fontFamily="monospace">
            GOLDEN ZONE (&gt; 0R &amp; LOW COST)
          </text>

          {ticks.map((v) => (
            <g key={v}>
              <line
                x1={pl}
                y1={yMap(v)}
                x2={W - pr}
                y2={yMap(v)}
                stroke={v === 0 ? "var(--box)" : "var(--line)"}
                strokeWidth={v === 0 ? "1.5" : "1"}
              />
              <text x={pl - 8} y={yMap(v) + 4} fill="var(--muted)" fontSize="10" fontFamily="monospace" textAnchor="end">
                {v > 0 ? `+${v}R` : `${v}R`}
              </text>
            </g>
          ))}
          {buyInRange ? (
            <>
              <line x1={pl} y1={buyY} x2={W - pr} y2={buyY} stroke="#f59e0b" strokeWidth="1.2" strokeDasharray="4 4" />
              <text x={W - pr} y={buyY - 4} fill="#f59e0b" fontSize="9.5" fontFamily="monospace" textAnchor="end">
                Always BUY ({alwaysBuyR >= 0 ? "+" : ""}{alwaysBuyR.toFixed(2)}R)
              </text>
            </>
          ) : (
            <text x={W - pr} y={pt - 7} fill="#f59e0b" fontSize="9.5" fontWeight="700" fontFamily="monospace" textAnchor="end">
              ↑ Always BUY drift: {alwaysBuyR >= 0 ? "+" : ""}{alwaysBuyR.toFixed(2)}R
            </text>
          )}

          {[0.1, 1, 10, 100].map((c) => (
            <g key={c}>
              <line x1={xMap(c)} y1={pt} x2={xMap(c)} y2={H - pb} stroke="var(--line)" strokeWidth="1" strokeDasharray="3 3" />
              <text x={xMap(c)} y={H - pb + 16} fill="var(--muted)" fontSize="10" fontFamily="monospace" textAnchor="middle">
                ${c}
              </text>
            </g>
          ))}
          <text x={(pl + W - pr) / 2} y={H - 8} fill="var(--muted)" fontSize="10" textAnchor="middle">
            Prompt-Cached Cost per 50,000 Scans (USD, Log Scale — Left is Cheaper)
          </text>

          {points.map((p, idx) => {
            const cx = xMap(p.cost50k);
            const cy = yMap(p.netR);
            const col = familyColor(p.family);
            const isSel = idx === selected;
            const labelRight = p.cost50k < 15;
            const lx = labelRight ? cx + 11 : cx - 11;
            const ly = cy + (idx % 2 === 0 ? 4 : -6);
            return (
              <g
                key={p.name}
                style={{ cursor: "pointer" }}
                onMouseEnter={() => setSelected(idx)}
                onClick={() => setSelected(idx)}
              >
                {isSel && <circle cx={cx} cy={cy} r={14} fill={col} fillOpacity={0.22} />}
                <circle
                  cx={cx}
                  cy={cy}
                  r={p.family === "talyon" ? 8.5 : 6.5}
                  fill={col}
                  stroke="var(--surface)"
                  strokeWidth={2}
                />
                {(idx < 3 || p.family === "talyon" || isSel) && (
                  <text
                    x={lx}
                    y={ly}
                    fill={isSel ? "var(--text)" : col}
                    fontSize="10"
                    fontWeight="700"
                    fontFamily="monospace"
                    textAnchor={labelRight ? "start" : "end"}
                  >
                    {p.shortName} ({p.netR >= 0 ? "+" : ""}{p.netR.toFixed(2)}R)
                  </text>
                )}
              </g>
            );
          })}
        </svg>
      </div>
      {active && (
        <div className="tb-inspector">
          <span>
            <strong>{active.shortName}</strong> · 3A Entry 1× {active.netR >= 0 ? "+" : ""}{active.netR.toFixed(2)}R · 3C Traps {active.agentic.toFixed(1)}
          </span>
          <span className="tb-inspector-muted">
            {active.ms.toFixed(1)} ms/item · {active.costLabel}
          </span>
        </div>
      )}
    </div>
  );
}

/* 2. Grouped Dual Horizontal Bar Chart */
export interface DualBarRow {
  label: string;
  a: number;
  b: number;
  aText?: string;
  bText?: string;
  meta?: string;
}

export function DualBarChart({
  title,
  subtitle,
  rows,
  labelA,
  labelB,
  colorA = "#d9a441",
  colorB = "#3b82f6",
  maxVal = 100,
}: {
  title: string;
  subtitle: string;
  rows: DualBarRow[];
  labelA: string;
  labelB: string;
  colorA?: string;
  colorB?: string;
  maxVal?: number;
}) {
  const [hoverIdx, setHoverIdx] = useState<number>(0);
  const W = 560;
  const pl = 144;
  const pr = 96;
  const pt = 14;
  const rowH = 38;
  const H = pt + rows.length * rowH + 14;
  const barW = W - pl - pr;
  const active = rows[hoverIdx] ?? rows[0];

  return (
    <div className="tb-chart-card">
      <div className="tb-chart-head">
        <div>
          <div className="tb-chart-title">{title}</div>
          <div className="tb-chart-sub">{subtitle}</div>
        </div>
      </div>
      <div className="tb-chart-legend">
        <span className="tb-legend-item"><span className="tb-legend-dot" style={{ background: colorA }} />{labelA}</span>
        <span className="tb-legend-item"><span className="tb-legend-dot" style={{ background: colorB }} />{labelB}</span>
      </div>
      <div className="tb-chart-svg-wrap">
        <svg className="tb-chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
          {[0, 0.25, 0.5, 0.75, 1].map((frac) => {
            const x = pl + frac * barW;
            return <line key={frac} x1={x} y1={pt - 4} x2={x} y2={H - 12} stroke="var(--line)" strokeWidth="1" />;
          })}
          {rows.map((r, i) => {
            const y = pt + i * rowH;
            const wa = Math.max(2, (Math.max(0, r.a) / maxVal) * barW);
            const wb = Math.max(2, (Math.max(0, r.b) / maxVal) * barW);
            const isSel = i === hoverIdx;
            return (
              <g
                key={r.label}
                style={{ cursor: "pointer" }}
                onMouseEnter={() => setHoverIdx(i)}
                onClick={() => setHoverIdx(i)}
              >
                {isSel && <rect x={4} y={y - 2} width={W - 8} height={rowH - 4} rx={6} fill="var(--high)" fillOpacity={0.65} />}
                <text x={pl - 10} y={y + 20} fill="var(--text)" fontSize="11.5" fontWeight={isSel ? "700" : "500"} textAnchor="end">
                  {r.label.slice(0, 20)}
                </text>
                <rect x={pl} y={y + 5} width={wa} height={10} rx={3} fill={colorA} />
                <text x={pl + wa + 6} y={y + 14} fill={colorA} fontSize="10.5" fontWeight="700" fontFamily="monospace">
                  {r.aText ?? r.a.toFixed(1)}
                </text>
                <rect x={pl} y={y + 18} width={wb} height={10} rx={3} fill={colorB} />
                <text x={pl + wb + 6} y={y + 27} fill={colorB} fontSize="10.5" fontWeight="700" fontFamily="monospace">
                  {r.bText ?? r.b.toFixed(1)}
                </text>
              </g>
            );
          })}
        </svg>
      </div>
      {active && (
        <div className="tb-inspector">
          <span>
            <strong>{active.label}</strong> · {labelA}: {active.aText ?? active.a.toFixed(1)} · {labelB}: {active.bText ?? active.b.toFixed(1)}
          </span>
          {active.meta && <span className="tb-inspector-muted">{active.meta}</span>}
        </div>
      )}
    </div>
  );
}

/* 3. Diverging Horizontal Bar Chart (Positive green/gold vs Negative red around zero line) */
export interface DivergingRow {
  label: string;
  value: number;
  secondary?: number;
  secondaryLabel?: string;
  family?: FamilyKind;
  unit?: string;
  meta?: string;
}

export function DivergingBarChart({
  title,
  subtitle,
  rows,
  unit = "R",
  headerRight,
  symlog = false,
}: {
  title: string;
  subtitle: string;
  rows: DivergingRow[];
  unit?: string;
  headerRight?: React.ReactNode;
  symlog?: boolean;
}) {
  const [hoverIdx, setHoverIdx] = useState<number>(0);
  const W = 560;
  const pl = 148;
  const pr = 64;
  const pt = 14;
  const rowH = 30;
  const H = pt + rows.length * rowH + 18;
  const plotW = W - pl - pr;

  const transform = (v: number) => {
    if (!symlog) return v;
    const s = Math.sign(v);
    return s * Math.log10(1 + Math.abs(v));
  };

  const vals = rows.map((r) => transform(r.value));
  const minV = Math.min(0, ...vals);
  const maxV = Math.max(0.01, ...vals);
  const span = Math.max(0.01, maxV - minV);
  const xOf = (tv: number) => pl + ((tv - minV) / span) * plotW;
  const zeroX = xOf(0);
  const active = rows[hoverIdx] ?? rows[0];

  const fmtVal = (v: number) => {
    const sign = v > 0 ? "+" : "";
    return `${sign}${v.toFixed(Math.abs(v) >= 100 ? 1 : 2)}${unit}`;
  };

  return (
    <div className="tb-chart-card">
      <div className="tb-chart-head">
        <div>
          <div className="tb-chart-title">{title}</div>
          <div className="tb-chart-sub">{subtitle}</div>
        </div>
        {headerRight}
      </div>
      <div className="tb-chart-svg-wrap">
        <svg className="tb-chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
          <line x1={zeroX} y1={pt - 4} x2={zeroX} y2={H - 12} stroke="var(--box)" strokeWidth="1.5" strokeDasharray="4 3" />
          <text x={zeroX} y={H - 2} fill="var(--muted)" fontSize="9.5" fontFamily="monospace" textAnchor="middle">
            0{unit}
          </text>

          {rows.map((r, i) => {
            const y = pt + i * rowH;
            const tv = transform(r.value);
            const xEnd = xOf(tv);
            const xStart = Math.min(zeroX, xEnd);
            const w = Math.max(2.5, Math.abs(xEnd - zeroX));
            const isSel = i === hoverIdx;
            const col =
              r.value > 0
                ? r.family === "talyon"
                  ? "#d9a441"
                  : r.family === "claude"
                  ? "#e07a5f"
                  : "#10b981"
                : r.value < 0
                ? "#ec635e"
                : "#64748b";
            const textRight = r.value >= 0;
            const tx = textRight ? xStart + w + 6 : Math.max(pl + 4, xStart - 6);
            return (
              <g
                key={r.label}
                style={{ cursor: "pointer" }}
                onMouseEnter={() => setHoverIdx(i)}
                onClick={() => setHoverIdx(i)}
              >
                {isSel && <rect x={4} y={y - 2} width={W - 8} height={rowH - 2} rx={5} fill="var(--high)" fillOpacity={0.65} />}
                <text x={pl - 10} y={y + 18} fill="var(--text)" fontSize="11.5" fontWeight={isSel || r.family === "talyon" ? "700" : "500"} textAnchor="end">
                  {r.label.slice(0, 20)}
                </text>
                <rect x={xStart} y={y + 6} width={w} height={15} rx={4} fill={col} />
                <text
                  x={textRight ? tx : xStart > pl + 56 ? xStart - 6 : xStart + w + 6}
                  y={y + 17}
                  fill={col}
                  fontSize="10.5"
                  fontWeight="700"
                  fontFamily="monospace"
                  textAnchor={textRight ? "start" : xStart > pl + 56 ? "end" : "start"}
                >
                  {fmtVal(r.value)}
                </text>
              </g>
            );
          })}
        </svg>
      </div>
      {active && (
        <div className="tb-inspector">
          <span>
            <strong>{active.label}</strong> · {fmtVal(active.value)}
            {active.secondary != null ? ` (${active.secondaryLabel ?? "2×"}: ${fmtVal(active.secondary)})` : ""}
          </span>
          {active.meta && <span className="tb-inspector-muted">{active.meta}</span>}
        </div>
      )}
    </div>
  );
}

/* 4. Log-Scale Magnitude Bar Chart (Latency µs->ms, Cost $/1M decisions) */
export interface LogBarRow {
  label: string;
  value: number;
  displayValue: string;
  color: string;
  meta?: string;
}

export function LogScaleBarChart({
  title,
  subtitle,
  rows,
  minFloor = 0.01,
}: {
  title: string;
  subtitle: string;
  rows: LogBarRow[];
  minFloor?: number;
}) {
  const [hoverIdx, setHoverIdx] = useState<number>(0);
  const W = 560;
  const pl = 165;
  const pr = 78;
  const pt = 14;
  const rowH = 34;
  const H = pt + rows.length * rowH + 14;
  const barW = W - pl - pr;

  const logMin = Math.log10(minFloor);
  const logMax = Math.log10(Math.max(minFloor * 10, ...rows.map((r) => Math.max(minFloor, r.value))));
  const widthOf = (v: number) => {
    const lv = Math.log10(Math.max(minFloor, v));
    return Math.max(8, ((lv - logMin) / Math.max(0.1, logMax - logMin)) * barW);
  };
  const active = rows[hoverIdx] ?? rows[0];

  return (
    <div className="tb-chart-card">
      <div className="tb-chart-head">
        <div>
          <div className="tb-chart-title">{title}</div>
          <div className="tb-chart-sub">{subtitle}</div>
        </div>
      </div>
      <div className="tb-chart-svg-wrap">
        <svg className="tb-chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
          {rows.map((r, i) => {
            const y = pt + i * rowH;
            const w = widthOf(r.value);
            const isSel = i === hoverIdx;
            return (
              <g
                key={r.label}
                style={{ cursor: "pointer" }}
                onMouseEnter={() => setHoverIdx(i)}
                onClick={() => setHoverIdx(i)}
              >
                {isSel && <rect x={4} y={y - 2} width={W - 8} height={rowH - 3} rx={6} fill="var(--high)" fillOpacity={0.65} />}
                <text x={pl - 10} y={y + 20} fill="var(--text)" fontSize="11.2" fontWeight={isSel ? "700" : "500"} textAnchor="end">
                  {r.label.slice(0, 23)}
                </text>
                <rect x={pl} y={y + 7} width={w} height={16} rx={4} fill={r.color} />
                <text x={pl + w + 8} y={y + 19} fill="var(--text)" fontSize="10.8" fontWeight="700" fontFamily="monospace">
                  {r.displayValue}
                </text>
              </g>
            );
          })}
        </svg>
      </div>
      {active && (
        <div className="tb-inspector">
          <span>
            <strong>{active.label}</strong> · {active.displayValue}
          </span>
          {active.meta && <span className="tb-inspector-muted">{active.meta}</span>}
        </div>
      )}
    </div>
  );
}
