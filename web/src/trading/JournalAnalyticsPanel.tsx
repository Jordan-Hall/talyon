import type React from "react";
import { useMemo, useState } from "react";
import {
  groupByCalendarDay,
  groupBySession,
  groupBySymbol,
  groupByWeekday,
  summarizeJournal,
  type BucketStats,
  type CalendarDayBucket,
  type ClosedTradeInput,
} from "./journal-analytics";
import { SessionHourHeatmap } from "./MarketHeatmap";

const MINUS = "\u2212";
const MONTHS = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];

function moneyAbs(v: number, currency: string): string {
  const abs = Math.abs(v).toLocaleString("en-GB", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const sym = currency === "USD" ? "$" : currency === "GBP" ? "£" : currency === "EUR" ? "€" : "";
  const tail = !sym && currency ? ` ${currency}` : "";
  return `${sym}${abs}${tail}`;
}

function formatSignedMoney(v: number, currency: string, withArrow = false): string {
  if (v > 1e-6) return `${withArrow ? "▲ " : ""}+${moneyAbs(v, currency)}`;
  if (v < -1e-6) return `${withArrow ? "▼ " : ""}${MINUS}${moneyAbs(v, currency)}`;
  return moneyAbs(0, currency);
}

function compactDayPnl(v: number): string {
  const s = v > 1e-6 ? "+" : v < -1e-6 ? MINUS : "";
  const a = Math.abs(v);
  if (a >= 1000) return `${s}${(a / 1000).toFixed(1)}k`;
  if (a >= 100) return `${s}${a.toFixed(0)}`;
  return `${s}${a.toFixed(1)}`;
}

function pnlColor(v: number): string | undefined {
  if (v > 1e-6) return "var(--gd-up, #3fbf7f)";
  if (v < -1e-6) return "var(--gd-down, #e0524f)";
  return undefined;
}

export function JournalAnalyticsPanel({
  rows,
  currency = "USD",
  multiDayRows,
  multiDayScopeLabel,
}: {
  rows: ClosedTradeInput[];
  currency?: string;
  multiDayRows?: ClosedTradeInput[];
  multiDayScopeLabel?: string;
}) {
  const spanRows = multiDayRows && multiDayRows.length > 0 ? multiDayRows : rows;
  const summary = useMemo(() => summarizeJournal(rows), [rows]);
  const sessions = useMemo(() => groupBySession(rows), [rows]);
  const weekdays = useMemo(() => groupByWeekday(spanRows), [spanRows]);
  const symbols = useMemo(() => groupBySymbol(rows), [rows]);
  const dayMap = useMemo(() => groupByCalendarDay(spanRows), [spanRows]);

  const curve = useMemo(() => {
    const chrono = [...rows].sort((a, b) => a.closeMs - b.closeMs);
    const pts = [0];
    let eq = 0;
    for (const r of chrono) {
      eq += r.net;
      pts.push(eq);
    }
    return pts;
  }, [rows]);

  const takeaway = useMemo(() => {
    const bestSession = sessions.filter((b) => b.trades >= 2 && b.netPnl > 0).sort((a, b) => b.netPnl - a.netPnl)[0];
    const worstDay = weekdays.filter((b) => b.trades >= 2 && b.netPnl < 0).sort((a, b) => a.netPnl - b.netPnl)[0];
    const parts: string[] = [];
    if (bestSession) {
      parts.push(`Strongest session: ${bestSession.label.split(" (")[0]} (${formatSignedMoney(bestSession.netPnl, currency)}, ${bestSession.winRatePct.toFixed(0)}% won)`);
    }
    if (worstDay) {
      parts.push(`Most losses on ${worstDay.label} (${formatSignedMoney(worstDay.netPnl, currency)})`);
    }
    return parts.join(" · ");
  }, [sessions, weekdays, currency]);

  const latest = useMemo(() => {
    const ms = spanRows.reduce((m, r) => Math.max(m, r.closeMs), 0);
    return ms > 0 ? new Date(ms) : new Date();
  }, [spanRows]);

  const [year, setYear] = useState(latest.getUTCFullYear());
  const [month, setMonth] = useState(latest.getUTCMonth());
  const [selectedDay, setSelectedDay] = useState<CalendarDayBucket | null>(null);

  if (rows.length === 0 && spanRows.length === 0) {
    return (
      <div style={cardStyle}>
        <strong>No closed trades in this range</strong>
        <p style={{ margin: 0, color: "var(--gd-muted, #8a97a8)", fontSize: 13 }}>
          Widen the date range to inspect your equity curve, daily calendar, and session results.
        </p>
      </div>
    );
  }

  const daysInMonth = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  const firstDow = (new Date(Date.UTC(year, month, 1)).getUTCDay() + 6) % 7;
  const monthBuckets: CalendarDayBucket[] = [];
  for (let d = 1; d <= daysInMonth; d++) {
    const key = `${year}-${String(month + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
    const b = dayMap.get(key);
    if (b) monthBuckets.push(b);
  }
  const maxAbsDay = Math.max(1, ...monthBuckets.map((b) => Math.abs(b.netPnl)));
  const monthNet = monthBuckets.reduce((a, b) => a + b.netPnl, 0);
  const upDays = monthBuckets.filter((b) => b.netPnl > 1e-6).length;
  const downDays = monthBuckets.filter((b) => b.netPnl < -1e-6).length;

  return (
    <div style={{ display: "grid", gap: 14 }}>
      {/* Scorecard + Equity Curve */}
      <section style={cardStyle}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-end", flexWrap: "wrap", gap: 8 }}>
          <div>
            <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>Net result</div>
            <div style={{ fontSize: 24, fontWeight: 600, color: pnlColor(summary.netPnl) ?? "inherit", fontVariantNumeric: "tabular-nums" }}>
              {formatSignedMoney(summary.netPnl, currency, true)}
            </div>
          </div>
          <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
            {summary.trades} trades · {summary.wins} won / {summary.losses} lost
          </div>
        </div>

        {curve.length >= 2 && <EquitySparkline points={curve} positive={summary.netPnl >= 0} />}

        {takeaway && (
          <div style={{ background: "var(--gd-surface-raised, #1a222c)", borderRadius: 10, padding: "8px 12px", fontSize: 12 }}>
            {takeaway}
          </div>
        )}

        <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(120px, 1fr))", gap: 8 }}>
          <Kpi label="Profit factor" value={summary.profitFactor.toFixed(2)} color={summary.profitFactor >= 1.2 ? "var(--gd-up, #3fbf7f)" : summary.profitFactor < 1 ? "var(--gd-down, #e0524f)" : undefined} />
          <Kpi label="Win rate" value={`${summary.winRatePct.toFixed(1)}%`} />
          <Kpi label="Average trade" value={formatSignedMoney(summary.expectancy, currency)} color={pnlColor(summary.expectancy)} />
          <Kpi label="Avg win / loss" value={`${summary.payoffRatio.toFixed(2)}x`} />
          <Kpi label="Max drawdown" value={`${MINUS}${moneyAbs(summary.maxDrawdown, currency)}`} color="var(--gd-down, #e0524f)" />
          <Kpi label="Streaks" value={`${summary.maxWinStreak}W / ${summary.maxLossStreak}L`} />
        </div>
      </section>

      {/* Monthly Calendar */}
      <section style={cardStyle}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <button type="button" onClick={() => { if (month === 0) { setMonth(11); setYear((y) => y - 1); } else setMonth((m) => m - 1); setSelectedDay(null); }} style={navBtnStyle}>‹</button>
          <div style={{ textAlign: "center" }}>
            <div style={{ fontWeight: 600 }}>{MONTHS[month]} {year}</div>
            <div style={{ fontSize: 12, color: pnlColor(monthNet) ?? "var(--gd-muted, #8a97a8)" }}>
              {formatSignedMoney(monthNet, currency, true)} · {upDays} up / {downDays} down
            </div>
          </div>
          <button type="button" onClick={() => { if (month === 11) { setMonth(0); setYear((y) => y + 1); } else setMonth((m) => m + 1); setSelectedDay(null); }} style={navBtnStyle}>›</button>
        </div>

        <div style={{ display: "grid", gridTemplateColumns: "repeat(7, minmax(0, 1fr))", gap: 4, fontSize: 11, textAlign: "center", color: "var(--gd-muted, #8a97a8)" }}>
          {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((d) => <div key={d}>{d}</div>)}
        </div>

        <div style={{ display: "grid", gridTemplateColumns: "repeat(7, minmax(0, 1fr))", gap: 4 }}>
          {Array.from({ length: firstDow }).map((_, i) => <div key={`pad-${i}`} />)}
          {Array.from({ length: daysInMonth }).map((_, idx) => {
            const d = idx + 1;
            const key = `${year}-${String(month + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
            const bucket = dayMap.get(key);
            const active = selectedDay?.dateKey === key;
            const intensity = bucket ? 0.14 + 0.30 * (Math.abs(bucket.netPnl) / maxAbsDay) : 0;
            const bg = !bucket
              ? "rgba(255,255,255,0.03)"
              : bucket.netPnl > 1e-6
                ? `rgba(63,191,127,${intensity.toFixed(2)})`
                : bucket.netPnl < -1e-6
                  ? `rgba(224,82,79,${intensity.toFixed(2)})`
                  : "rgba(255,255,255,0.08)";
            return (
              <button
                key={key}
                type="button"
                disabled={!bucket}
                onClick={() => bucket && setSelectedDay(active ? null : bucket)}
                style={{
                  minHeight: 54,
                  borderRadius: 6,
                  padding: "4px 6px",
                  border: active ? "1.5px solid var(--gd-accent, #d9a441)" : "1px solid rgba(255,255,255,0.06)",
                  background: bg,
                  color: "inherit",
                  cursor: bucket ? "pointer" : "default",
                  display: "flex",
                  flexDirection: "column",
                  justifyContent: "space-between",
                  textAlign: "left",
                }}
              >
                <span style={{ fontSize: 10, color: "var(--gd-muted, #8a97a8)" }}>{d}</span>
                {bucket && (
                  <div style={{ fontVariantNumeric: "tabular-nums" }}>
                    <div style={{ fontSize: 11, fontWeight: 700, color: pnlColor(bucket.netPnl) ?? "inherit" }}>
                      {compactDayPnl(bucket.netPnl)}
                    </div>
                    <div style={{ fontSize: 10, color: "var(--gd-muted, #8a97a8)" }}>{bucket.trades}t</div>
                  </div>
                )}
              </button>
            );
          })}
        </div>

        {selectedDay && (
          <div style={{ borderTop: "1px solid var(--gd-line, #22303d)", paddingTop: 10, display: "grid", gap: 6 }}>
            <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13, fontWeight: 600 }}>
              <span>{selectedDay.dateKey} · {selectedDay.trades} trades</span>
              <span style={{ color: pnlColor(selectedDay.netPnl) ?? "inherit" }}>
                {formatSignedMoney(selectedDay.netPnl, currency, true)}
              </span>
            </div>
            {selectedDay.rows.map((r) => (
              <div key={r.id} style={{ display: "flex", justifyContent: "space-between", fontSize: 12 }}>
                <span>{r.symbol} · {r.side.toLowerCase() === "buy" ? "▲ Buy" : "▼ Sell"} {r.lots.toFixed(2)}</span>
                <span style={{ fontWeight: 600, color: pnlColor(r.net) ?? "inherit" }}>
                  {formatSignedMoney(r.net, currency, true)}
                </span>
              </div>
            ))}
          </div>
        )}
      </section>

      <SessionHourHeatmap rows={spanRows} currency={currency} {...(multiDayScopeLabel ? { scopeLabel: multiDayScopeLabel } : {})} />

      <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(280px, 1fr))", gap: 14 }}>
        {sessions.length > 0 && <BreakdownBars title="By trading session" subtitle="UTC entry time" buckets={sessions} currency={currency} />}
        {weekdays.length > 0 && (
          <BreakdownBars
            title="By day of week"
            subtitle={multiDayScopeLabel ? `${multiDayScopeLabel} · net result and win rate` : "Net result and win rate"}
            buckets={weekdays}
            currency={currency}
          />
        )}
        {symbols.length > 0 && <BreakdownBars title="By market" subtitle="Best and worst markets" buckets={symbols.slice(0, 10)} currency={currency} />}
      </div>
    </div>
  );
}

function EquitySparkline({ points, positive }: { points: number[]; positive: boolean }) {
  const minV = Math.min(0, ...points);
  const maxV = Math.max(0, ...points);
  const span = Math.max(1e-6, maxV - minV);
  const W = 500;
  const H = 88;
  const pad = 8;
  const yOf = (v: number) => pad + (H - pad * 2) * (1 - (v - minV) / span);
  const zeroY = yOf(0);
  const coords = points.map((v, i) => [points.length > 1 ? (W * i) / (points.length - 1) : 0, yOf(v)] as const);
  const lineD = coords.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
  const fillD = `${lineD} L${W},${zeroY.toFixed(1)} L0,${zeroY.toFixed(1)} Z`;
  const stroke = positive ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)";

  return (
    <svg viewBox={`0 0 ${W} ${H}`} style={{ width: "100%", height: H, display: "block" }} role="img" aria-label="Cumulative equity curve">
      <line x1="0" y1={zeroY} x2={W} y2={zeroY} stroke="var(--gd-line, #22303d)" strokeDasharray="4 4" strokeWidth="1.2" />
      <path d={fillD} fill={stroke} opacity="0.14" />
      <path d={lineD} fill="none" stroke={stroke} strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" />
      {coords.length > 0 && <circle cx={coords[coords.length - 1]![0]} cy={coords[coords.length - 1]![1]} r="4" fill={stroke} />}
    </svg>
  );
}

function BreakdownBars({ title, subtitle, buckets, currency }: { title: string; subtitle: string; buckets: BucketStats[]; currency: string }) {
  const maxAbs = Math.max(1, ...buckets.map((b) => Math.abs(b.netPnl)));
  return (
    <section style={cardStyle}>
      <div>
        <div style={{ fontWeight: 600, fontSize: 14 }}>{title}</div>
        <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>{subtitle}</div>
      </div>
      <div style={{ display: "grid", gap: 8 }}>
        {buckets.map((b) => {
          const color = pnlColor(b.netPnl) ?? "var(--gd-muted, #8a97a8)";
          const pct = Math.max(4, Math.min(100, (Math.abs(b.netPnl) / maxAbs) * 100));
          return (
            <div key={b.key} style={{ display: "grid", gap: 4 }}>
              <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12 }}>
                <span>{b.label} · {b.trades}t ({b.winRatePct.toFixed(0)}% won)</span>
                <strong style={{ color, fontVariantNumeric: "tabular-nums" }}>
                  {formatSignedMoney(b.netPnl, currency, true)}
                </strong>
              </div>
              <div style={{ height: 6, borderRadius: 3, background: "rgba(255,255,255,0.08)", overflow: "hidden" }}>
                <div style={{ width: `${pct}%`, height: "100%", background: color }} />
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function Kpi({ label, value, color }: { label: string; value: string; color?: string | undefined }) {
  return (
    <div style={{ background: "var(--gd-surface-raised, #1a222c)", borderRadius: 10, padding: "8px 10px" }}>
      <div style={{ fontSize: 11, color: "var(--gd-muted, #8a97a8)" }}>{label}</div>
      <div style={{ fontSize: 14, fontWeight: 600, color: color ?? "inherit", marginTop: 2, fontVariantNumeric: "tabular-nums" }}>{value}</div>
    </div>
  );
}

const cardStyle: React.CSSProperties = {
  background: "var(--gd-panel, #121820)",
  border: "1px solid var(--gd-line, #22303d)",
  borderRadius: 14,
  padding: 14,
  display: "grid",
  gap: 12,
};

const navBtnStyle: React.CSSProperties = {
  background: "var(--gd-surface-raised, #1a222c)",
  border: "1px solid var(--gd-line, #22303d)",
  borderRadius: 8,
  color: "inherit",
  padding: "4px 12px",
  cursor: "pointer",
  fontSize: 16,
};
