import { useCallback, useSyncExternalStore } from 'react';

type Importance = 'low' | 'medium' | 'high';
type Preference = 'all' | 'medium_high' | 'high';
export type NewsRelease = { release_id: string | null; scheduled_ts: number | null; title: string; currency: string; importance: Importance; actual: string; forecast: string | null; previous: string | null };
type Notice = NewsRelease & { key: string };
type Snapshot = { enabled: boolean; importance: Preference; notices: readonly Notice[] };
const WINDOW_MS = 24 * 60 * 60 * 1000;
const MAX_SEEN = 4096;
function matches(preference: Preference, importance: Importance): boolean { return preference === 'all' || (preference === 'medium_high' && importance !== 'low') || importance === 'high'; }
function text(value: unknown, maximum: number): value is string { return typeof value === 'string' && value.length <= maximum; }
function record(value: unknown): value is Record<string, unknown> { return typeof value === 'object' && value !== null && !Array.isArray(value); }
export function newsRelease(value: unknown): NewsRelease | null {
  if (!record(value)) return null;
  const row = value;
  if (!text(row.title, 2000) || !row.title.trim() || !text(row.currency, 16) || !row.currency.trim() || !text(row.actual, 256) || !row.actual.trim()) return null;
  if (!(row.forecast === null || text(row.forecast, 256)) || !(row.previous === null || text(row.previous, 256))) return null;
  const hasIdentity = Object.prototype.hasOwnProperty.call(row, 'release_id');
  const hasSchedule = Object.prototype.hasOwnProperty.call(row, 'scheduled_ts');
  if (hasIdentity !== hasSchedule) return null;
  if (hasIdentity && (typeof row.release_id !== 'string' || !/^news-[0-9a-f]{64}$/.test(row.release_id) || typeof row.scheduled_ts !== 'number' || !Number.isFinite(row.scheduled_ts) || row.scheduled_ts <= 0 || row.scheduled_ts > 8_640_000_000_000)) return null;
  const importance = row.importance;
  if (importance !== 'low' && importance !== 'medium' && importance !== 'high') return null;
  return { release_id: typeof row.release_id === 'string' && row.release_id ? row.release_id : null, scheduled_ts: typeof row.scheduled_ts === 'number' && row.scheduled_ts > 0 ? row.scheduled_ts : null, title: row.title, currency: row.currency, importance, actual: row.actual, forecast: row.forecast, previous: row.previous };
}

/** One account's opt-in notices within this browser sign-in; never writes settings remotely. */
export class NewsNotices {
  private snapshot: Snapshot = { enabled: false, importance: 'high', notices: [] };
  private readonly seen = new Map<string, { received: number; scheduled: number | null }>();
  private latestScheduled = 0;
  private readonly listeners = new Set<() => void>();
  constructor(private readonly now: () => number = Date.now) {}
  readonly getSnapshot = (): Snapshot => this.snapshot;
  readonly subscribe = (listener: () => void): (() => void) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  private update(snapshot: Snapshot): void { this.snapshot = snapshot; for (const listener of this.listeners) listener(); }
  configure(enabled: boolean, importance: Preference): void {
    this.update({ ...this.snapshot, enabled, importance, notices: enabled ? this.snapshot.notices.filter(notice => matches(importance, notice.importance)) : [] });
  }
  dismiss(key: string): void { this.update({ ...this.snapshot, notices: this.snapshot.notices.filter(notice => notice.key !== key) }); }
  receive(value: unknown): void {
    const release = newsRelease(value); if (!release) return;
    const now = this.now();
    if (release.scheduled_ts !== null) this.latestScheduled = Math.max(this.latestScheduled, release.scheduled_ts);
    for (const [key, entry] of this.seen) if (entry.received < now - WINDOW_MS || (entry.scheduled !== null && entry.scheduled < this.latestScheduled - 900)) this.seen.delete(key);
    if (release.scheduled_ts !== null && release.scheduled_ts < this.latestScheduled - 900) return;
    const key = release.release_id ?? JSON.stringify(release.scheduled_ts === null
      ? [release.title, release.currency, release.actual, release.forecast, release.previous]
      : [release.scheduled_ts, release.title, release.currency]);
    if (this.seen.has(key)) return;
    // Suppress new arrivals on overflow rather than forget IDs and repeat bursts.
    if (this.seen.size >= MAX_SEEN) return;
    this.seen.set(key, { received: now, scheduled: release.scheduled_ts });
    const { enabled, importance } = this.snapshot;
    if (!enabled || !matches(importance, release.importance)) return;
    this.update({ ...this.snapshot, notices: [{ ...release, key }, ...this.snapshot.notices].slice(0, 5) });
  }
}
const sessions = new WeakMap<object, Map<string, NewsNotices>>();
const inactive = new NewsNotices();
export function newsNoticesFor(context: object, scope: string | null): NewsNotices {
  if (scope === null) return inactive;
  let accounts = sessions.get(context);
  if (!accounts) { accounts = new Map(); sessions.set(context, accounts); }
  let notices = accounts.get(scope);
  if (!notices) { notices = new NewsNotices(); accounts.set(scope, notices); }
  return notices;
}
export function useNewsNotices(context: object, scope: string | null) {
  const store = newsNoticesFor(context, scope);
  const snapshot = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  const receive = useCallback((value: unknown) => { if (scope !== null) store.receive(value); }, [scope, store]);
  return { store, snapshot, receive };
}
export function NewsReleaseNotices({ store, snapshot, choices = true }: { store: NewsNotices; snapshot: Snapshot; choices?: boolean }) {
  if (!choices && !snapshot.notices.length) return null;
  return <section className="trading-news-notices" aria-label="Economic release notices">{choices && <details>
    <summary>Economic release notices{snapshot.notices.length ? ` · ${snapshot.notices.length} new` : ''}</summary>
    <div className="trading-news-controls">
      <label><input type="checkbox" checked={snapshot.enabled} onChange={event => store.configure(event.target.checked, snapshot.importance)} /> Show in-page release notices</label>
      <label>Importance<select disabled={!snapshot.enabled} value={snapshot.importance} onChange={event => {
        const value = event.target.value;
        if (value === 'all' || value === 'medium_high' || value === 'high') store.configure(snapshot.enabled, value);
      }}><option value="all">All releases</option><option value="medium_high">Medium and high</option><option value="high">High only</option></select></label>
    </div>
    <p>Shown while this trading page is open. Preferences apply to this broker account for this sign-in.</p>
    {snapshot.enabled && !snapshot.notices.length && <p>No matching releases received in this account session.</p>}
    </details>}
    <div aria-live="polite" aria-relevant="additions" className="trading-news-list">
      {snapshot.notices.map(notice => <article key={notice.key} className="trading-news-release">
        <header><strong>{notice.title}</strong><span>{notice.currency} · {notice.importance}</span></header>
        <p><b>Actual {notice.actual}</b> · Forecast {notice.forecast ?? 'Not available'} · Previous {notice.previous ?? 'Not available'}</p>
        {notice.scheduled_ts !== null && <time dateTime={new Date(notice.scheduled_ts * 1000).toISOString()}>{new Date(notice.scheduled_ts * 1000).toLocaleString()}</time>}
        <button className="trading-secondary" onClick={() => store.dismiss(notice.key)} aria-label={`Dismiss ${notice.title}`}>Dismiss</button>
      </article>)}
    </div>
  </section>;
}
