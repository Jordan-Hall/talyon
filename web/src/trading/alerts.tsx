import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent } from "react";
import type { CoreState, Trading } from "../api/trading";
import { displayPrice } from "./format";
import {
  statusWords, alertStoreFor, describe, draftOf, levelOf, type Alert, type AlertDraft, type AlertStore,
  type Direction, type FlowEvent, type Sound, type Trigger, SOUNDS,
} from "./alert-rules";
import { priceAlertEvaluator, stepPriceAlert } from "../wasm/alerts";
import { chartMarkets } from "./markets";
import {DEFAULT_MARKET} from "./markets";

type Kind = Trigger["type"];
const KINDS: { value: Kind; label: string }[] = [
  { value: "above", label: "At or above" },
  { value: "below", label: "At or below" },
  { value: "cross", label: "Crosses" },
  { value: "pct_move", label: "Moves by %" },
  { value: "orderflow", label: "Order flow (Bitcoin)" },
];
const WINDOWS = [
  { ms: 300_000, label: "5 minutes" }, { ms: 900_000, label: "15 minutes" }, { ms: 3_600_000, label: "1 hour" },
  { ms: 14_400_000, label: "4 hours" }, { ms: 86_400_000, label: "1 day" },
];

/** The form's fields, as text, so half-typed numbers are kept. */
export interface AlertForm {
  symbol: string; kind: Kind; level: string; direction: Direction; pct: string; windowMs: number;
  event: FlowEvent; side: "bid" | "ask" | "mid"; every: boolean; cooldownMin: string; expires: string;
  note: string; sound: Sound; paused: boolean; webhookUrl: string;
}

export function emptyForm(symbol: string): AlertForm {
  return { symbol, kind: "cross", level: "", direction: "either", pct: "1", windowMs: 3_600_000, event: "large_trade",
    side: "mid", every: false, cooldownMin: "1", expires: "", note: "", sound: "default", paused: false, webhookUrl: "" };
}

function localInput(ms: number | null): string {
  if (ms === null) return "";
  const d = new Date(ms);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

export function formOf(alert: Alert): AlertForm {
  const t = alert.trigger;
  return {
    ...emptyForm(alert.symbol),
    kind: t.type,
    level: levelOf(t)?.toString() ?? "",
    direction: t.type === "cross" || t.type === "pct_move" ? t.direction : "either",
    pct: t.type === "pct_move" ? String(t.pct) : "1",
    windowMs: t.type === "pct_move" ? t.window_ms : 3_600_000,
    event: t.type === "orderflow" ? t.event : "large_trade",
    side: alert.side, every: alert.repeat === "every", cooldownMin: String(alert.cooldown_ms / 60_000),
    expires: localInput(alert.expires_ms), note: alert.note, sound: alert.sound, paused: alert.paused,
    webhookUrl: alert.webhook_url ?? "",
  };
}

/** The rule a form describes, or why it cannot be saved yet. */
export function draftFromForm(f: AlertForm): AlertDraft | string {
  if (!f.symbol.trim()) return "Choose a market.";
  let trigger: Trigger;
  if (f.kind === "above" || f.kind === "below" || f.kind === "cross") {
    const level = Number(f.level);
    if (!f.level.trim() || !Number.isFinite(level) || level <= 0) return "Enter the price to watch.";
    trigger = f.kind === "cross" ? { type: "cross", level, direction: f.direction } : { type: f.kind, level };
  } else if (f.kind === "pct_move") {
    const pct = Number(f.pct);
    if (!Number.isFinite(pct) || pct <= 0 || pct > 100) return "Enter a move between 0 and 100%.";
    trigger = { type: "pct_move", pct, window_ms: f.windowMs, direction: f.direction };
  } else {
    if (!f.symbol.toUpperCase().startsWith("BTC")) return "Order-flow alerts work on Bitcoin for now: gold's order flow is read on your phone, not by the engine.";
    trigger = { type: "orderflow", event: f.event, min_qty: null };
  }
  const cooldown = Number(f.cooldownMin);
  if (f.every && (!Number.isFinite(cooldown) || cooldown < 0)) return "Enter the pause between repeats in minutes.";
  const expires = f.expires ? new Date(f.expires).getTime() : null;
  if (expires !== null && !Number.isFinite(expires)) return "Enter a valid expiry.";
  const webhook = f.webhookUrl.trim();
  if (webhook && (!webhook.startsWith("https://") || webhook.length > 500 || /\s/.test(webhook))) {
    return "The webhook must be an https:// address.";
  }
  return {
    symbol: f.symbol.trim(), trigger, side: f.side, repeat: f.every ? "every" : "once",
    cooldown_ms: f.every ? Math.round(cooldown * 60_000) : 60_000, expires_ms: expires,
    note: f.note.trim().slice(0, 1000), sound: f.sound, paused: f.paused,
    ...(webhook ? { webhook_url: webhook } : {}),
  };
}

function useAlerts(store: AlertStore, report: (e: unknown) => void) {
  const alerts = useSyncExternalStore(store.subscribe, store.snapshot, store.snapshot);
  useEffect(() => {
    const request = new AbortController();
    let loading = false;
    async function refresh() {
      if (document.hidden || loading) return;
      loading = true;
      try { await store.refresh(request.signal); } catch (error) { if (!request.signal.aborted) report(error); } finally { loading = false; }
    }
    void refresh();
    const timer = window.setInterval(() => void refresh(), 15_000);
    const resume = () => void refresh();
    document.addEventListener("visibilitychange", resume);
    return () => { request.abort(); clearInterval(timer); document.removeEventListener("visibilitychange", resume); };
  }, [store, report]);
  return alerts;
}

export function PriceAlerts({ api, state, report, brandName = "Trading" }: {
  api: Trading; state: CoreState | null; report: (error: unknown) => void; brandName?: string;
}) {
  const store = alertStoreFor(api);
  const alerts = useAlerts(store, report);
  const symbols = Object.keys(state?.specs ?? {}).sort();
  const [form, setForm] = useState<AlertForm>(() => emptyForm(symbols[0] ?? DEFAULT_MARKET));
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [more, setMore] = useState(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const set = (patch: Partial<AlertForm>) => setForm(f => ({ ...f, ...patch }));
  const draft = draftFromForm(form);
  const quote = state?.quotes[form.symbol];
  const now = quote ? form.side === "bid" ? quote.bid : form.side === "ask" ? quote.ask : quote.bid + (quote.ask - quote.bid) / 2 : null;
  const price = (p: number) => state ? displayPrice(p, form.symbol, state) : String(p);
  const kinds = KINDS.filter(k => k.value !== "orderflow" || store.orderflowOn() || form.kind === "orderflow");

  async function act(work: () => Promise<unknown>) {
    setBusy(true);
    try { await work(); } catch (error) { report(error); } finally { if (mounted.current) setBusy(false); }
  }
  function submit(event: FormEvent) {
    event.preventDefault();
    if (typeof draft === "string" || busy) return;
    // Ask once, at the moment it matters, so an alert can show while this tab is in the background.
    if (typeof Notification !== "undefined" && Notification.permission === "default") void Notification.requestPermission().catch(() => undefined);
    void act(async () => { await store.save(draft, editing ?? undefined); if (mounted.current) { setEditing(null); setForm(emptyForm(form.symbol)); } });
  }
  function edit(alert: Alert) { setEditing(alert.id); setForm(formOf(alert)); }
  const changes = (alert: Alert, patch: Partial<AlertDraft>) => act(() => store.save({ ...draftOf(alert), ...patch }, alert.id));

  return <section className="trading-panel" aria-label="Price alerts">
    <header><span className="trading-eyebrow">Price alerts</span><h2>Be ready for the next move</h2>
      <p>Your alerts are the same on the website and in the app. They are watched with your broker's prices while the app or this page is open.</p></header>
    <form onSubmit={submit} className="trading-alert-form">
      <label>Market{symbols.length
        ? <select value={form.symbol} disabled={busy} onChange={e => set({ symbol: e.target.value })}>{[...new Set([...chartMarkets(symbols), form.symbol])].map(name => <option key={name}>{name}</option>)}</select>
        : <input value={form.symbol} disabled={busy} onChange={e => set({ symbol: e.target.value.toUpperCase() })} />}</label>
      <label>Condition<select value={form.kind} disabled={busy} onChange={e => set({ kind: e.target.value as Kind })}>{kinds.map(k => <option key={k.value} value={k.value}>{k.label}</option>)}</select></label>
      {(form.kind === "above" || form.kind === "below" || form.kind === "cross") &&
        <label>Price level<input type="number" step="any" min="0" value={form.level} disabled={busy} onChange={e => set({ level: e.target.value })} /></label>}
      {form.kind === "pct_move" && <>
        <label>Move (%)<input type="number" step="any" min="0" max="100" value={form.pct} disabled={busy} onChange={e => set({ pct: e.target.value })} /></label>
        <label>Within<select value={form.windowMs} disabled={busy} onChange={e => set({ windowMs: Number(e.target.value) })}>{WINDOWS.map(w => <option key={w.ms} value={w.ms}>{w.label}</option>)}</select></label>
      </>}
      {(form.kind === "cross" || form.kind === "pct_move") &&
        <label>Direction<select value={form.direction} disabled={busy} onChange={e => set({ direction: e.target.value as Direction })}>
          <option value="either">Either way</option><option value="up">▲ Up</option><option value="down">▼ Down</option></select></label>}
      {form.kind === "orderflow" &&
        <label>Event<select value={form.event} disabled={busy} onChange={e => set({ event: e.target.value as FlowEvent })}>
          <option value="large_trade">Large trade</option><option value="sweep">Sweep</option><option value="iceberg">Iceberg</option></select></label>}
      {now !== null && <p className="trading-alert-quote">{form.side.charAt(0).toUpperCase() + form.side.slice(1)} now <strong>{price(now)}</strong></p>}
      <label className="trading-alert-once"><input type="checkbox" checked={form.every} disabled={busy} onChange={e => set({ every: e.target.checked })} />Every time</label>
      {form.every && <label>Pause between alerts (minutes)<input type="number" min="0" step="any" value={form.cooldownMin} disabled={busy} onChange={e => set({ cooldownMin: e.target.value })} /></label>}
      <label className="trading-alert-note">Note<input maxLength={1000} value={form.note} disabled={busy} onChange={e => set({ note: e.target.value })} placeholder="What are you watching for?" /></label>
      <button type="button" className="trading-link" onClick={() => setMore(m => !m)}>{more ? "Fewer options" : "More options"}</button>
      {more && <>
        <label>Quote<select value={form.side} disabled={busy} onChange={e => set({ side: e.target.value as AlertForm["side"] })}>
          <option value="bid">Bid</option><option value="mid">Mid</option><option value="ask">Ask</option></select></label>
        <label>Expires (optional)<input type="datetime-local" value={form.expires} disabled={busy} onChange={e => set({ expires: e.target.value })} /></label>
        <label>Sound<select value={form.sound} disabled={busy} onChange={e => set({ sound: e.target.value as Sound })}>{SOUNDS.map(s => <option key={s} value={s}>{s.charAt(0).toUpperCase() + s.slice(1)}</option>)}</select></label>
        <label>Webhook URL (optional)<input type="url" maxLength={500} value={form.webhookUrl} disabled={busy} onChange={e => set({ webhookUrl: e.target.value })} placeholder="https://..." /></label>
      </>}
      {typeof draft === "string" && form.level !== "" && <p role="status">{draft}</p>}
      <button type="submit" disabled={busy || typeof draft === "string"}>{busy ? (editing ? "Saving…" : "Adding…") : editing ? "Save alert" : "Add alert"}</button>
      {editing && <button type="button" disabled={busy} onClick={() => { setEditing(null); setForm(emptyForm(form.symbol)); }}>Cancel</button>}
    </form>
    <div className="trading-alert-list" aria-live="polite">
      {!store.loaded && <p>Loading your alerts…</p>}
      {store.loaded && alerts.length === 0 && <p>No price alerts yet. Choose a market and a price above, then Add alert, or long-press a price on the chart.</p>}
      {alerts.map(alert => <article className="trading-alert-card" key={alert.id}>
        <div><span className="trading-eyebrow">{statusWords(alert)} · {alert.repeat === "once" ? "Once" : "Every time"}</span>
          <h3>{describe(alert, p => state ? displayPrice(p, alert.symbol, state) : String(p))}</h3>
          {alert.note && <p>{alert.note}</p>}
          <small>Fired {alert.fired_count === 1 ? "once" : `${alert.fired_count} times`}{alert.last_fired_ms !== null ? ` · last ${new Date(alert.last_fired_ms).toLocaleString()}` : ""}{alert.expires_ms !== null ? ` · expires ${new Date(alert.expires_ms).toLocaleString()}` : ""}</small></div>
        <div className="trading-toolbar">
          <button disabled={busy} onClick={() => edit(alert)} aria-label={`Edit ${alert.symbol} alert`}>Edit</button>
          {(alert.status === "watching" || alert.status === "paused") &&
            <button disabled={busy} onClick={() => void changes(alert, { paused: !alert.paused })}>{alert.paused ? "Resume alert" : "Pause alert"}</button>}
          <button disabled={busy} onClick={() => void act(() => store.remove(alert.id))} aria-label={`Remove ${alert.symbol} alert`}>Remove</button>
        </div>
      </article>)}
    </div>
    <p className="trading-muted">If your phone is off, {brandName}'s server watches your alerts with its own prices; they can differ slightly from your broker's.</p>
  </section>;
}

/**
 * Watches the member's alerts on this page's broker quotes while it is
 * open, with the shared rule. A firing is claimed at the hub first; only the
 * claim that wins notifies, so the phone and the hub's backstop never repeat it.
 */
export function AlertWatcher({ api, state, report, onFired }: {
  api: Trading; state: CoreState | null; report: (error: unknown) => void;
  onFired?: (title: string, body: string, symbol: string) => void;
}) {
  const store = alertStoreFor(api);
  const alerts = useAlerts(store, report);
  const memory = useRef(new Map<string, unknown>());
  const [banner, setBanner] = useState<string | null>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  useEffect(() => {
    if (!state) return;
    let cancelled = false;
    void priceAlertEvaluator().then(fn => {
      if (!fn || cancelled) return;
      for (const alert of alerts) {
        if (alert.status !== "watching" || alert.trigger.type === "orderflow") continue;
        const quote = state.quotes[alert.symbol];
        if (!quote) continue;
        const price = alert.side === "bid" ? quote.bid : alert.side === "ask" ? quote.ask : quote.bid + (quote.ask - quote.bid) / 2;
        const key = `${alert.id}:${alert.version}`;
        const step = stepPriceAlert(fn, alert, memory.current.get(key) ?? null, price, quote.time_ms);
        if (!step) continue;
        memory.current.set(key, step.state);
        if (step.fired && step.triggerId && step.text) {
          const [title, body] = step.text;
          void store.api.claim(alert.id, { trigger_id: step.triggerId, version: alert.version, at_ms: step.fired.at_ms, price: step.fired.price })
            .catch(() => ({ notify: true, reason: "offline" }))
            .then(claim => {
              if (!claim.notify || !live.current) return;
              setBanner(`${title}: ${body}`);
              onFired?.(title, body, alert.symbol);
              if (alert.sound !== "silent" && typeof Notification !== "undefined" && Notification.permission === "granted") {
                new Notification(title, { body, tag: `price-alert-${step.triggerId}` });
              }
              void store.refresh().catch(report);
            });
        }
      }
    });
    return () => { cancelled = true; };
  }, [state, alerts, store, report, onFired]);
  return banner ? <p role="alert" className="trading-alert-banner">{banner} <button onClick={() => setBanner(null)}>Dismiss</button></p> : null;
}
