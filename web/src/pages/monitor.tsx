// Super-Admin Platform Monitoring & Observability Dashboard (/monitor).
// Shows live service heartbeats, OpenTelemetry trace throughput, delivery
// latency percentiles, brand fleet overview, and cross-brand audit logs.

import { PageTitle } from "../app/PageTitle";
import { siteOf } from "../api/types";
import { useCallback, useEffect, useMemo, useState } from "react";

import { Admin } from "../api/admin";
import { friendlyError } from "../api/http";
import { useApp } from "../app/context";
import { brandUrls } from "../brand/urls";
import { ErrorNote, Loading } from "../ui/ui";
import "./monitor.css";

interface ServiceRow {
  service: string;
  up: boolean;
  detail: string;
  seen_ms: number | null;
  down_since_ms: number | null;
}

interface TelemetryState {
  enabled: boolean;
  endpoint: string;
  service: string;
  sent_batches: number;
  sent_spans: number;
  failed_batches: number;
  last_error: string | null;
}

interface SpeedRow {
  kind: string;
  who: string;
  count: number;
  p50_ms: number;
  p95_ms: number;
  max_ms: number;
}

interface TenantRow {
  id: string;
  name: string;
  status: string;
  registration: string;
  platform: boolean;
}

interface AuditRow {
  id: number;
  tenant_id: string;
  at_ms: number;
  actor: number | null;
  action: string;
  target: string;
}

interface DiagSummary {
  total_accounts: number;
  active_sessions: number;
  revoked_sessions: number;
  active_leases: number;
  mt5_login_errors: number;
  broker_disconnects: number;
  order_refusals: number;
}

interface DiagAccountRow {
  id: number;
  tenant_id: string;
  user_id: number;
  user_name: string;
  user_email: string;
  user_status: string;
  login: number;
  login_masked: string;
  server: string;
  broker: string;
  mode: string;
  session_state: string;
  last_device: string;
  last_session_ms: number | null;
  app_version: string;
  lease_live: boolean;
  lease_device: string | null;
  drops_window: number;
  login_errors_window: number;
  refusals_window: number;
  last_event_ms: number | null;
  last_event_message: string | null;
  last_trace_id: string | null;
  diagnosis: string;
}

interface DiagIncidentRow {
  id: number;
  tenant_id: string;
  user_id: number;
  user_name: string;
  user_email: string;
  account: number;
  account_masked: string;
  device_model: string;
  app_version: string;
  at_ms: number;
  level: string;
  kind: string;
  category: string;
  message: string;
  trace_id: string | null;
}

interface PerfSummary {
  trades: number;
  wins: number;
  losses: number;
  breakeven: number;
  win_rate_pct: number;
  total_won_usd: number;
  total_lost_usd: number;
  net_pnl_usd: number;
  profit_factor: number;
  total_lots: number;
  avg_lot_size: number;
  weighted_pnl_per_1_lot_usd: number;
  equal_weight_0_10_lot_won_usd: number;
  equal_weight_0_10_lot_lost_usd: number;
  equal_weight_0_10_lot_net_usd: number;
  equal_weight_1_00_lot_net_usd: number;
  r_tracked_trades: number;
  avg_r: number;
  net_r: number;
}

interface PerfCurrencyRow {
  currency: string;
  fx_to_usd: number;
  trades: number;
  wins: number;
  losses: number;
  breakeven: number;
  win_rate_pct: number;
  gross_won: number;
  gross_lost: number;
  net_pnl: number;
  net_pnl_usd: number;
  profit_factor: number;
  total_lots: number;
  avg_lot_size: number;
  avg_pnl_per_lot: number;
}

interface PerfSymbolRow {
  symbol: string;
  trades: number;
  wins: number;
  losses: number;
  win_rate_pct: number;
  total_lots: number;
  gross_won_usd: number;
  gross_lost_usd: number;
  net_pnl_usd: number;
  avg_pnl_per_1_lot_usd: number;
}

interface PerfPayload {
  anonymized: boolean;
  days: number;
  broker_only: boolean;
  summary: PerfSummary;
  by_currency: PerfCurrencyRow[];
  by_symbol: PerfSymbolRow[];
  privacy: {
    anonymized: boolean;
    opted_in_users: number;
    opted_out_users: number;
    contributing_traders: number;
    fx_rates_note: string;
  };
}

const PERF_WINDOWS = [
  { days: 7, label: "7d" },
  { days: 30, label: "30d" },
  { days: 90, label: "90d" },
  { days: 0, label: "All time" },
] as const;

function fmtUsd(v: number, signed = false): string {
  const abs = Math.abs(v).toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  if (v < 0) return `-$${abs}`;
  return signed && v > 0 ? `+$${abs}` : `$${abs}`;
}

function fmtMoney(v: number, ccy: string, signed = false): string {
  const sym = ccy === "GBP" ? "£" : ccy === "EUR" ? "€" : ccy === "USD" ? "$" : `${ccy} `;
  const abs = Math.abs(v).toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  if (v < 0) return `-${sym}${abs}`;
  return signed && v > 0 ? `+${sym}${abs}` : `${sym}${abs}`;
}

const CATEGORY_LABELS: Record<string, { label: string; tone: "is-down" | "is-warn" | "is-up" | "is-muted" }> = {
  mt5_login_error: { label: "MT5 LOGIN FAIL", tone: "is-down" },
  network_lost: { label: "NETWORK LOST", tone: "is-down" },
  mobile_handoff: { label: "MOBILE HANDOFF", tone: "is-warn" },
  broker_closed: { label: "BROKER CLOSED", tone: "is-warn" },
  timeout: { label: "TIMEOUT", tone: "is-warn" },
  order_refused: { label: "ORDER REFUSED", tone: "is-warn" },
  reconnected: { label: "RECONNECTED", tone: "is-up" },
  engine_warning: { label: "ENGINE WARN", tone: "is-warn" },
  error: { label: "ERROR", tone: "is-down" },
};

const WINDOWS = [
  { hours: 1, label: "1h" },
  { hours: 6, label: "6h" },
  { hours: 24, label: "24h" },
  { hours: 168, label: "7d" },
] as const;

const SERVICE_NAMES: Record<string, string> = {
  desk: "Desk engine",
  watcher: "Telegram watcher",
  strategies: "Strategy runner",
};

function relativeAgo(ms: number | null): string {
  if (!ms) return "Never";
  const diff = Math.max(0, Date.now() - ms);
  if (diff < 60_000) return `${Math.max(1, Math.round(diff / 1000))}s ago`;
  if (diff < 3_600_000) return `${Math.round(diff / 60_000)}m ago`;
  if (diff < 86_400_000) return `${Math.round(diff / 3_600_000)}h ago`;
  return new Date(ms).toLocaleDateString();
}

export function MonitorPage() {
  const { hub, brand, capabilities } = useApp();
  const admin = useMemo(() => new Admin(hub), [hub]);
  const [hours, setHours] = useState<number>(24);
  const [perfDays, setPerfDays] = useState<number>(30);
  const [perfSource, setPerfSource] = useState<"trade" | "all">("trade");
  const [anonymizeDiag, setAnonymizeDiag] = useState<boolean>(true);
  const [promoCopied, setPromoCopied] = useState<boolean>(false);
  const [diagFilter, setDiagFilter] = useState("");
  const [auditFilter, setAuditFilter] = useState("");
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState("");
  const [updatedAt, setUpdatedAt] = useState<number | null>(null);

  const [services, setServices] = useState<ServiceRow[]>([]);
  const [telemetry, setTelemetry] = useState<TelemetryState | null>(null);
  const [speed, setSpeed] = useState<SpeedRow[]>([]);
  const [tenants, setTenants] = useState<TenantRow[]>([]);
  const [channelCount, setChannelCount] = useState<{ total: number; enabled: number } | null>(null);
  const [userCount, setUserCount] = useState<number | null>(null);
  const [accountCount, setAccountCount] = useState<number | null>(null);
  const [audit, setAudit] = useState<AuditRow[]>([]);
  const [diagSummary, setDiagSummary] = useState<DiagSummary | null>(null);
  const [diagAccounts, setDiagAccounts] = useState<DiagAccountRow[]>([]);
  const [diagIncidents, setDiagIncidents] = useState<DiagIncidentRow[]>([]);
  const [perf, setPerf] = useState<PerfPayload | null>(null);

  const canMonitor =
    capabilities.includes("channels.manage") ||
    capabilities.includes("tenants.manage") ||
    capabilities.includes("audit.view_all");

  useEffect(() => {
    document.title = `Monitoring · ${siteOf(brand).name}`;
  }, [brand]);

  const load = useCallback(
    async (silent = false) => {
      if (!canMonitor) {
        setLoading(false);
        return;
      }
      if (!silent) setRefreshing(true);
      try {
        const [st, tel, spd, tns, chs, usrs, accs, aud, diag, perfData] = await Promise.all([
          capabilities.includes("channels.manage") ? admin.status().catch(() => null) : Promise.resolve(null),
          capabilities.includes("users.view") ? admin.telemetryStatus().catch(() => null) : Promise.resolve(null),
          capabilities.includes("channels.manage") ? admin.speed(hours).catch(() => null) : Promise.resolve(null),
          capabilities.includes("tenants.manage") ? admin.tenants().catch(() => null) : Promise.resolve(null),
          capabilities.includes("channels.manage") ? admin.platformChannels().catch(() => null) : Promise.resolve(null),
          capabilities.includes("users.view") ? admin.users().catch(() => null) : Promise.resolve(null),
          capabilities.includes("accounts.view") ? admin.accounts().catch(() => null) : Promise.resolve(null),
          capabilities.includes("audit.view_all") ? admin.platformAudit().catch(() => null) : Promise.resolve(null),
          capabilities.includes("audit.view_all")
            ? admin.platformDiagnostics(hours, 80, "", anonymizeDiag).catch(() => null)
            : Promise.resolve(null),
          capabilities.includes("audit.view_all")
            ? admin.platformPerformance(perfDays, perfSource).catch(() => null)
            : Promise.resolve(null),
        ]);
        if (st) setServices(st.services);
        if (tel) setTelemetry(tel);
        if (spd) setSpeed(spd.summaries);
        if (tns) setTenants(tns.map((row) => row.tenant));
        if (chs) {
          setChannelCount({
            total: chs.length,
            enabled: chs.filter((c) => c.enabled).length,
          });
        }
        if (usrs) setUserCount(usrs.length);
        if (accs) setAccountCount(accs.length);
        if (aud) setAudit(aud);
        if (diag) {
          setDiagSummary(diag.summary);
          setDiagAccounts(diag.accounts);
          setDiagIncidents(diag.incidents);
        }
        if (perfData) setPerf(perfData);
        setUpdatedAt(Date.now());
        setError("");
      } catch (e) {
        setError(friendlyError(e));
      } finally {
        setLoading(false);
        setRefreshing(false);
      }
    },
    [admin, anonymizeDiag, canMonitor, capabilities, hours, perfDays, perfSource],
  );

  useEffect(() => {
    void load(false);
    const timer = setInterval(() => void load(true), 10_000);
    return () => clearInterval(timer);
  }, [load]);

  const downCount = services.filter((s) => !s.up).length;
  const otelOk = telemetry ? telemetry.enabled && telemetry.failed_batches === 0 : true;
  const allHealthy = downCount === 0 && otelOk;

  const telemetryBase =
    typeof window !== "undefined" &&
    window.location.hostname.toLowerCase().startsWith("monitoring.")
      ? "/telemetry"
      : `${brandUrls().api}/telemetry`;

  const filteredDiagAccounts = useMemo(() => {
    const q = diagFilter.trim().toLowerCase();
    if (!q) return diagAccounts;
    return diagAccounts.filter(
      (a) =>
        a.user_name.toLowerCase().includes(q) ||
        a.user_email.toLowerCase().includes(q) ||
        a.tenant_id.toLowerCase().includes(q) ||
        String(a.login).includes(q) ||
        a.server.toLowerCase().includes(q) ||
        a.last_device.toLowerCase().includes(q) ||
        a.diagnosis.toLowerCase().includes(q),
    );
  }, [diagAccounts, diagFilter]);

  const filteredDiagIncidents = useMemo(() => {
    const q = diagFilter.trim().toLowerCase();
    if (!q) return diagIncidents.slice(0, 50);
    return diagIncidents
      .filter(
        (inc) =>
          inc.user_name.toLowerCase().includes(q) ||
          inc.user_email.toLowerCase().includes(q) ||
          inc.tenant_id.toLowerCase().includes(q) ||
          String(inc.account).includes(q) ||
          inc.device_model.toLowerCase().includes(q) ||
          inc.category.toLowerCase().includes(q) ||
          inc.message.toLowerCase().includes(q),
      )
      .slice(0, 50);
  }, [diagIncidents, diagFilter]);

  const filteredAudit = useMemo(() => {
    const q = auditFilter.trim().toLowerCase();
    if (!q) return audit.slice(0, 40);
    return audit
      .filter(
        (r) =>
          r.action.toLowerCase().includes(q) ||
          r.target.toLowerCase().includes(q) ||
          r.tenant_id.toLowerCase().includes(q),
      )
      .slice(0, 40);
  }, [audit, auditFilter]);

  if (!canMonitor) {
    return (
      <section className="mon-page">
        <div className="mon-panel">
          <PageTitle>Monitoring</PageTitle>
          <p className="muted">Super-admin permissions are required to view platform observability.</p>
        </div>
      </section>
    );
  }

  return (
    <section className="mon-page">
      <header className="mon-header">
        <div>
          <div className="mon-status-line">
            <span className={`mon-dot ${allHealthy ? "is-up" : "is-down"}`} aria-hidden="true" />
            <span className="mon-status-label">
              {allHealthy
                ? "All monitored services operational"
                : downCount > 0
                  ? `${downCount} service${downCount === 1 ? "" : "s"} not working`
                  : services.length === 0
                    ? "No services are being watched"
                    : telemetry?.enabled
                      ? "Services are up, but some of their reports failed to send"
                      : "Services are up, but their reporting is turned off"}
            </span>
            {updatedAt && <span className="mon-muted">· Updated {relativeAgo(updatedAt)}</span>}
          </div>
          <PageTitle>Monitoring</PageTitle>
        </div>
        <div className="mon-actions">
          <button
            type="button"
            className={`button${anonymizeDiag ? " primary" : ""}`}
            aria-pressed={anonymizeDiag}
            title="Hide names, emails, and raw MT5 login numbers across Monitoring"
            onClick={() => setAnonymizeDiag((v) => !v)}
          >
            {anonymizeDiag ? "Anonymised: ON" : "Anonymised: OFF"}
          </button>
          <button
            type="button"
            className="button"
            disabled={refreshing}
            onClick={() => void load(false)}
          >
            {refreshing ? "Refreshing…" : "Refresh"}
          </button>
          <a
            className="button primary"
            href={
              typeof window !== "undefined" &&
              window.location.hostname.toLowerCase().startsWith("monitoring.")
                ? "/telemetry/"
                : `${brandUrls().api}/telemetry/`
            }
            target="_blank"
            rel="noreferrer"
          >
            Jaeger Traces ↗
          </a>
        </div>
      </header>

      <ErrorNote message={error} />
      {loading && <Loading what="live platform telemetry" />}

      {diagSummary &&
        (diagSummary.mt5_login_errors >= 3 ||
          diagSummary.revoked_sessions > 0 ||
          diagSummary.broker_disconnects >= 5) && (
          <div className="mon-promo-box" role="alert">
            <p className="mon-promo-text">
              <strong>Proactive Operations Alert:</strong>{" "}
              {diagSummary.mt5_login_errors >= 3 &&
                `${diagSummary.mt5_login_errors} MT5 login failures in the last ${hours}h · `}
              {diagSummary.revoked_sessions > 0 &&
                `${diagSummary.revoked_sessions} account${diagSummary.revoked_sessions === 1 ? "" : "s"} with revoked refresh sessions (update app & re-sign in) · `}
              {diagSummary.broker_disconnects >= 5 &&
                `${diagSummary.broker_disconnects} broker disconnects in the last ${hours}h`}
            </p>
          </div>
        )}

      <div className="mon-kpi-strip">
        <div className="mon-kpi">
          <span>Services up</span>
          <strong className={downCount === 0 ? "is-up" : "is-down"}>
            {services.length - downCount} / {services.length || "—"}
          </strong>
        </div>
        <div className="mon-kpi">
          <span>OTel spans sent</span>
          <strong>{telemetry ? telemetry.sent_spans.toLocaleString() : "—"}</strong>
        </div>
        <div className="mon-kpi">
          <span>OTel batches failed</span>
          <strong className={telemetry && telemetry.failed_batches > 0 ? "is-down" : "is-up"}>
            {telemetry ? telemetry.failed_batches : "—"}
          </strong>
        </div>
        <div className="mon-kpi">
          <span>Active brands</span>
          <strong>{tenants.length || "—"}</strong>
        </div>
        <div className="mon-kpi">
          <span>Users / Accounts</span>
          <strong>
            {userCount ?? "—"} / {accountCount ?? "—"}
          </strong>
        </div>
      </div>

      {perf && (
        <section className="mon-panel" aria-labelledby="mon-perf-title">
          <div className="mon-panel-head">
            <div>
              <h2 id="mon-perf-title">Anonymised Platform Performance &amp; Normalised Stats</h2>
              <span className="mon-privacy-pill">
                100% Anonymised · Opt-in only ({perf.privacy.opted_in_users} opted in · {perf.privacy.opted_out_users} opted out · {perf.privacy.contributing_traders} active)
              </span>
            </div>
            <div className="mon-perf-controls">
              <div className="mon-window-bar" role="group" aria-label="Performance timeframe">
                {PERF_WINDOWS.map((w) => (
                  <button
                    key={w.days}
                    type="button"
                    className={`mon-window-btn${perfDays === w.days ? " is-active" : ""}`}
                    aria-pressed={perfDays === w.days}
                    onClick={() => setPerfDays(w.days)}
                  >
                    {w.label}
                  </button>
                ))}
              </div>
              <div className="mon-window-bar" role="group" aria-label="Trade source">
                <button
                  type="button"
                  className={`mon-window-btn${perfSource === "trade" ? " is-active" : ""}`}
                  aria-pressed={perfSource === "trade"}
                  onClick={() => setPerfSource("trade")}
                >
                  Broker trades
                </button>
                <button
                  type="button"
                  className={`mon-window-btn${perfSource === "all" ? " is-active" : ""}`}
                  aria-pressed={perfSource === "all"}
                  onClick={() => setPerfSource("all")}
                >
                  All journal
                </button>
              </div>
            </div>
          </div>

          <div className="mon-diag-kpis">
            <div className="mon-diag-kpi">
              <span>Total won (USD norm.)</span>
              <strong className="is-up">{fmtUsd(perf.summary.total_won_usd, true)}</strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Total lost (USD norm.)</span>
              <strong className="is-down">{fmtUsd(-perf.summary.total_lost_usd)}</strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Net P&amp;L (USD norm.)</span>
              <strong className={perf.summary.net_pnl_usd >= 0 ? "is-up" : "is-down"}>
                {fmtUsd(perf.summary.net_pnl_usd, true)}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Win rate / PF</span>
              <strong>
                {perf.summary.win_rate_pct.toFixed(1)}% · PF {perf.summary.profit_factor.toFixed(2)}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Total lots (avg lot)</span>
              <strong>
                {perf.summary.total_lots.toFixed(2)} ({perf.summary.avg_lot_size.toFixed(2)})
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Normalised @ 0.10 lot</span>
              <strong className={perf.summary.equal_weight_0_10_lot_net_usd >= 0 ? "is-up" : "is-down"}>
                {fmtUsd(perf.summary.equal_weight_0_10_lot_net_usd, true)}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Normalised @ 1.00 lot</span>
              <strong className={perf.summary.equal_weight_1_00_lot_net_usd >= 0 ? "is-up" : "is-down"}>
                {fmtUsd(perf.summary.equal_weight_1_00_lot_net_usd, true)}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Weighted $/1.00 lot · Avg R</span>
              <strong>
                {fmtUsd(perf.summary.weighted_pnl_per_1_lot_usd, true)} ·{" "}
                {perf.summary.r_tracked_trades > 0 ? `${perf.summary.avg_r >= 0 ? "+" : ""}${perf.summary.avg_r.toFixed(2)}R` : "—"}
              </strong>
            </div>
          </div>

          {perf.by_currency.length > 0 && (
            <>
              <h3 className="mon-subhead">Raw totals by account currency (exact currency + lot volume)</h3>
              <div className="mon-table-wrap">
                <table className="mon-table">
                  <thead>
                    <tr>
                      <th>Currency</th>
                      <th>Trades</th>
                      <th>Win %</th>
                      <th>Gross Won</th>
                      <th>Gross Lost</th>
                      <th>Net P&amp;L</th>
                      <th>Total Lots</th>
                      <th>Avg Lot</th>
                      <th>Net / 1.00 Lot</th>
                    </tr>
                  </thead>
                  <tbody>
                    {perf.by_currency.map((c) => (
                      <tr key={c.currency}>
                        <td className="mon-mono"><strong>{c.currency}</strong></td>
                        <td className="mon-mono">{c.trades} ({c.wins}W/{c.losses}L)</td>
                        <td className="mon-mono">{c.win_rate_pct.toFixed(1)}%</td>
                        <td className="mon-mono is-up">{fmtMoney(c.gross_won, c.currency, true)}</td>
                        <td className="mon-mono is-down">{fmtMoney(-c.gross_lost, c.currency)}</td>
                        <td className={`mon-mono ${c.net_pnl >= 0 ? "is-up" : "is-down"}`}>
                          {fmtMoney(c.net_pnl, c.currency, true)}
                        </td>
                        <td className="mon-mono">{c.total_lots.toFixed(2)}</td>
                        <td className="mon-mono">{c.avg_lot_size.toFixed(2)}</td>
                        <td className="mon-mono">{fmtMoney(c.avg_pnl_per_lot, c.currency, true)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}

          {perf.by_symbol.length > 0 && (
            <>
              <h3 className="mon-subhead">Top instruments (anonymised · USD &amp; lot normalised)</h3>
              <div className="mon-table-wrap">
                <table className="mon-table">
                  <thead>
                    <tr>
                      <th>Symbol</th>
                      <th>Trades</th>
                      <th>Win %</th>
                      <th>Total Lots</th>
                      <th>Won (USD)</th>
                      <th>Lost (USD)</th>
                      <th>Net (USD)</th>
                      <th>USD / 1.00 Lot</th>
                    </tr>
                  </thead>
                  <tbody>
                    {perf.by_symbol.slice(0, 10).map((s) => (
                      <tr key={s.symbol}>
                        <td className="mon-mono"><strong>{s.symbol}</strong></td>
                        <td className="mon-mono">{s.trades}</td>
                        <td className="mon-mono">{s.win_rate_pct.toFixed(1)}%</td>
                        <td className="mon-mono">{s.total_lots.toFixed(2)}</td>
                        <td className="mon-mono is-up">{fmtUsd(s.gross_won_usd, true)}</td>
                        <td className="mon-mono is-down">{fmtUsd(-s.gross_lost_usd)}</td>
                        <td className={`mon-mono ${s.net_pnl_usd >= 0 ? "is-up" : "is-down"}`}>
                          {fmtUsd(s.net_pnl_usd, true)}
                        </td>
                        <td className="mon-mono">{fmtUsd(s.avg_pnl_per_1_lot_usd, true)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}

          <div className="mon-promo-box">
            <p className="mon-promo-text">
              <strong>Promo-ready anonymised summary ({perfDays === 0 ? "All time" : `Last ${perfDays}d`}):</strong>{" "}
              {perf.summary.trades.toLocaleString()} closed trades across {perf.summary.total_lots.toFixed(2)} lots ·{" "}
              {perf.summary.win_rate_pct.toFixed(1)}% win rate · {fmtUsd(perf.summary.total_won_usd, true)} gross won /{" "}
              {fmtUsd(-perf.summary.total_lost_usd)} gross lost ({fmtUsd(perf.summary.net_pnl_usd, true)} net USD norm.) ·{" "}
              Lot-normalised: {fmtUsd(perf.summary.equal_weight_0_10_lot_net_usd, true)} at 0.10 lots (
              {fmtUsd(perf.summary.equal_weight_1_00_lot_net_usd, true)} at 1.00 lot).{" "}
              <span className="mon-muted">
                Strictly anonymised opt-in aggregates per our Terms. Past performance is not indicative of future results.
              </span>
            </p>
            <button
              type="button"
              className="button primary"
              onClick={() => {
                const winLabel = perfDays === 0 ? "All-time" : `Last ${perfDays} days`;
                const text =
                  `${siteOf(brand).name} Anonymised Community Stats (${winLabel}): ` +
                  `${perf.summary.trades.toLocaleString()} closed trades across ${perf.summary.total_lots.toFixed(2)} lots | ` +
                  `Win rate ${perf.summary.win_rate_pct.toFixed(1)}% | Profit Factor ${perf.summary.profit_factor.toFixed(2)} | ` +
                  `Gross Won ${fmtUsd(perf.summary.total_won_usd, true)} | Gross Lost ${fmtUsd(-perf.summary.total_lost_usd)} | ` +
                  `Net ${fmtUsd(perf.summary.net_pnl_usd, true)} (USD normalised) | ` +
                  `Equal-lot normalised: ${fmtUsd(perf.summary.equal_weight_0_10_lot_net_usd, true)} @ 0.10 lots (${fmtUsd(perf.summary.equal_weight_1_00_lot_net_usd, true)} @ 1.00 lot). ` +
                  `100% anonymised from opted-in accounts (opt out anytime in Account settings). Past performance does not guarantee future results.`;
                void navigator.clipboard?.writeText(text);
                setPromoCopied(true);
                window.setTimeout(() => setPromoCopied(false), 2500);
              }}
            >
              {promoCopied ? "Copied ✓" : "Copy promo summary"}
            </button>
          </div>
          <p className="mon-muted">{perf.privacy.fx_rates_note}</p>
        </section>
      )}

      {diagSummary && (
        <section className="mon-panel" aria-labelledby="mon-diag-title">
          <div className="mon-panel-head">
            <h2 id="mon-diag-title">MT5 Connections, Sessions &amp; Disconnects</h2>
            <input
              type="search"
              className="mon-search"
              placeholder="Search user, brand, MT5 login, or error…"
              aria-label="Filter MT5 accounts and disconnect events"
              value={diagFilter}
              onChange={(e) => setDiagFilter(e.target.value)}
            />
          </div>

          <div className="mon-diag-kpis">
            <div className="mon-diag-kpi">
              <span>MT5 login errors ({hours}h)</span>
              <strong className={diagSummary.mt5_login_errors > 0 ? "is-down" : "is-up"}>
                {diagSummary.mt5_login_errors}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Broker drops ({hours}h)</span>
              <strong className={diagSummary.broker_disconnects > 0 ? "is-warn" : "is-up"}>
                {diagSummary.broker_disconnects}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Revoked sessions</span>
              <strong className={diagSummary.revoked_sessions > 0 ? "is-down" : "is-up"}>
                {diagSummary.revoked_sessions}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Order refusals ({hours}h)</span>
              <strong className={diagSummary.order_refusals > 0 ? "is-warn" : "is-up"}>
                {diagSummary.order_refusals}
              </strong>
            </div>
            <div className="mon-diag-kpi">
              <span>Live trading leases</span>
              <strong className="is-up">{diagSummary.active_leases}</strong>
            </div>
          </div>

          <h3 className="mon-subhead">
            Accounts &amp; session health ({filteredDiagAccounts.length})
          </h3>
          {filteredDiagAccounts.length === 0 ? (
            <p className="mon-muted">No MT5 accounts match this filter.</p>
          ) : (
            <div className="mon-list">
              {filteredDiagAccounts.map((a) => {
                const pillTone =
                  a.session_state === "revoked" || a.login_errors_window > 0
                    ? "is-down"
                    : a.drops_window >= 3
                      ? "is-warn"
                      : a.lease_live || a.session_state === "active"
                        ? "is-up"
                        : "is-muted";
                const pillLabel =
                  a.session_state === "revoked"
                    ? "SESSION REVOKED"
                    : a.login_errors_window > 0
                      ? `${a.login_errors_window} LOGIN ERR`
                      : a.lease_live
                        ? "LEASE LIVE"
                        : a.session_state.toUpperCase();
                return (
                  <div key={a.id} className="mon-row">
                    <div className="mon-row-main">
                      <span
                        className={`mon-dot ${pillTone === "is-up" ? "is-up" : "is-down"}`}
                        aria-hidden="true"
                      />
                      <div>
                        <strong>
                          {a.user_name || a.user_email}{" "}
                          <span className="mon-mono">({a.tenant_id})</span> · MT5{" "}
                          <span className="mon-mono">{anonymizeDiag ? a.login_masked || "••••" : a.login}</span> · {a.server}
                        </strong>
                        <p>
                          {a.diagnosis}
                          {a.last_device ? ` · Device: ${a.last_device}` : ""}
                          {a.app_version ? ` (v${a.app_version})` : ""}
                          {a.drops_window > 0 ? ` · ${a.drops_window} drops/${hours}h` : ""}
                          {a.last_event_ms ? ` · Last event ${relativeAgo(a.last_event_ms)}` : ""}
                        </p>
                      </div>
                    </div>
                    <span className={`mon-pill ${pillTone}`}>{pillLabel}</span>
                  </div>
                );
              })}
            </div>
          )}

          <h3 className="mon-subhead">
            Live disconnect, login &amp; failure stream ({filteredDiagIncidents.length})
          </h3>
          {filteredDiagIncidents.length === 0 ? (
            <p className="mon-muted">No disconnect or MT5 login errors recorded.</p>
          ) : (
            <div className="mon-table-wrap">
              <table className="mon-table">
                <thead>
                  <tr>
                    <th>Time</th>
                    <th>User / Brand</th>
                    <th>MT5 / Device</th>
                    <th>Cause</th>
                    <th>Detail</th>
                    <th>Trace</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredDiagIncidents.map((inc) => {
                    const cat = CATEGORY_LABELS[inc.category] ?? {
                      label: inc.category.toUpperCase(),
                      tone: "is-muted" as const,
                    };
                    return (
                      <tr key={inc.id}>
                        <td className="mon-mono">{relativeAgo(inc.at_ms)}</td>
                        <td>
                          <strong>{inc.user_name || inc.user_email || `user:${inc.user_id}`}</strong>{" "}
                          <span className="mon-mono">({inc.tenant_id})</span>
                        </td>
                        <td className="mon-mono">
                          {anonymizeDiag
                            ? inc.account_masked || "—"
                            : inc.account > 0
                              ? inc.account
                              : "—"}
                          {inc.device_model ? ` · ${inc.device_model}` : ""}
                        </td>
                        <td>
                          <span className={`mon-pill ${cat.tone}`}>{cat.label}</span>
                        </td>
                        <td className="mon-diag-msg">{inc.message}</td>
                        <td>
                          {inc.trace_id ? (
                            <a
                              className="mon-trace-link"
                              href={`${telemetryBase}/trace/${inc.trace_id}`}
                              target="_blank"
                              rel="noreferrer"
                            >
                              {inc.trace_id.slice(0, 8)} ↗
                            </a>
                          ) : (
                            <span className="mon-muted">—</span>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}

      <div className="mon-grid">
        <section className="mon-panel" aria-labelledby="mon-services-title">
          <div className="mon-panel-head">
            <h2 id="mon-services-title">Core Services</h2>
            <span className="mon-muted">10s live poll</span>
          </div>
          <div className="mon-list">
            <div className="mon-row">
              <div className="mon-row-main">
                <span className="mon-dot is-up" aria-hidden="true" />
                <div>
                  <strong>Talyon Hub API &amp; Web</strong>
                  <p>Primary hub responding normally</p>
                </div>
              </div>
              <span className="mon-pill is-up">UP</span>
            </div>
            {services.map((s) => (
              <div key={s.service} className="mon-row">
                <div className="mon-row-main">
                  <span className={`mon-dot ${s.up ? "is-up" : "is-down"}`} aria-hidden="true" />
                  <div>
                    <strong>{SERVICE_NAMES[s.service] ?? s.service}</strong>
                    <p>
                      {s.detail ? `${s.detail} · ` : ""}
                      Seen {relativeAgo(s.seen_ms)}
                      {!s.up && s.down_since_ms ? ` · Down since ${relativeAgo(s.down_since_ms)}` : ""}
                    </p>
                  </div>
                </div>
                <span className={`mon-pill ${s.up ? "is-up" : "is-down"}`}>
                  {s.up ? "UP" : "DOWN"}
                </span>
              </div>
            ))}
            {telemetry && (
              <div className="mon-row">
                <div className="mon-row-main">
                  <span
                    className={`mon-dot ${telemetry.enabled && telemetry.failed_batches === 0 ? "is-up" : "is-down"}`}
                    aria-hidden="true"
                  />
                  <div>
                    <strong>OpenTelemetry Collector ({telemetry.service})</strong>
                    <p>
                      {telemetry.enabled ? telemetry.endpoint : "Disabled"}
                      {telemetry.last_error ? ` · ${telemetry.last_error}` : ""}
                    </p>
                  </div>
                </div>
                <span className={`mon-pill ${telemetry.enabled ? "is-up" : "is-down"}`}>
                  {telemetry.enabled ? "LIVE" : "OFF"}
                </span>
              </div>
            )}
          </div>
        </section>

        <section className="mon-panel" aria-labelledby="mon-fleet-title">
          <div className="mon-panel-head">
            <h2 id="mon-fleet-title">Brands &amp; Channels</h2>
            <span className="mon-muted">
              {channelCount ? `${channelCount.enabled}/${channelCount.total} channels active` : ""}
            </span>
          </div>
          <div className="mon-list">
            {tenants.map((t) => (
              <div key={t.id} className="mon-row">
                <div className="mon-row-main">
                  <span
                    className={`mon-dot ${t.status === "active" ? "is-up" : "is-down"}`}
                    aria-hidden="true"
                  />
                  <div>
                    <strong>
                      {t.name} <span className="mon-mono">({t.id})</span>
                    </strong>
                    <p>
                      Registration: {t.registration}
                      {t.platform ? " · Platform owner" : ""}
                    </p>
                  </div>
                </div>
                <span className={`mon-pill ${t.status === "active" ? "is-up" : "is-down"}`}>
                  {t.status.toUpperCase()}
                </span>
              </div>
            ))}
            {tenants.length === 0 && <p className="mon-muted">No brand records returned.</p>}
          </div>
        </section>
      </div>

      <section className="mon-panel" aria-labelledby="mon-speed-title">
        <div className="mon-panel-head">
          <h2 id="mon-speed-title">Delivery &amp; Execution Latency</h2>
          <div className="mon-window-tabs" role="group" aria-label="Latency window">
            {WINDOWS.map((w) => (
              <button
                key={w.hours}
                type="button"
                aria-pressed={hours === w.hours}
                onClick={() => setHours(w.hours)}
              >
                {w.label}
              </button>
            ))}
          </div>
        </div>
        {speed.length === 0 ? (
          <p className="mon-muted">No latency samples recorded in this window.</p>
        ) : (
          <div className="mon-table-wrap">
            <table className="mon-table">
              <thead>
                <tr>
                  <th>Flow</th>
                  <th>Scope</th>
                  <th>Samples</th>
                  <th>p50</th>
                  <th>p95</th>
                  <th>Max</th>
                </tr>
              </thead>
              <tbody>
                {speed.map((s, idx) => (
                  <tr key={`${s.kind}-${s.who}-${idx}`}>
                    <td><strong>{s.kind}</strong></td>
                    <td>{s.who && s.who !== "all" ? s.who : "All devices"}</td>
                    <td className="mon-mono">{s.count}</td>
                    <td className="mon-mono">{Math.round(s.p50_ms)} ms</td>
                    <td className="mon-mono">{Math.round(s.p95_ms)} ms</td>
                    <td className="mon-mono">{Math.round(s.max_ms)} ms</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section className="mon-panel" aria-labelledby="mon-audit-title">
        <div className="mon-panel-head">
          <h2 id="mon-audit-title">Cross-Brand Audit Stream</h2>
          <input
            type="search"
            className="mon-search"
            placeholder="Filter action, brand, or target…"
            aria-label="Filter audit events"
            value={auditFilter}
            onChange={(e) => setAuditFilter(e.target.value)}
          />
        </div>
        {filteredAudit.length === 0 ? (
          <p className="mon-muted">No matching audit events.</p>
        ) : (
          <div className="mon-table-wrap">
            <table className="mon-table">
              <thead>
                <tr>
                  <th>Time</th>
                  <th>Brand</th>
                  <th>Action</th>
                  <th>Target</th>
                  <th>Actor</th>
                </tr>
              </thead>
              <tbody>
                {filteredAudit.map((r) => (
                  <tr key={r.id}>
                    <td className="mon-mono">{new Date(r.at_ms).toLocaleString()}</td>
                    <td className="mon-mono">{r.tenant_id}</td>
                    <td><strong>{r.action}</strong></td>
                    <td className="mon-mono">{r.target}</td>
                    <td className="mon-mono">{r.actor ?? "system"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </section>
  );
}
