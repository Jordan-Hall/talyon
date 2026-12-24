// The building blocks of Home and of the sections the hub is growing into
// (docs/superpowers/specs/2026-09-30-unified-platform-analysis.md, phases 2-4):
// live calls, traders, events and news. The same components as the
// Android app's ui/HomeComponents.kt (docs/DESIGN.md, Section components).
// Each takes the data shape the hub will send; until it does, each shows
// SectionUnavailable, never sample data.

import { useEffect, useState, type ReactNode } from "react";

import { Link } from "../app/router";
import { formatMoney } from "../trading/format";

/** A weekly live call (Phase 4: `live_session`). */
export interface LiveSession {
  id: string;
  title: string;
  host: string;
  startsAtMs: number;
  durationMinutes: number;
  /** Whether this member asked for the T-24h and T-15m reminders. */
  alertsOn: boolean;
  joinUrl?: string | undefined;
}

/** A trader at the brand (Phase 4: the provider profile, `/v1/providers`). */
export interface TraderProfile {
  id: number;
  name: string;
  specialisms: string[];
  bio: string;
  following: boolean;
}

/** A hub meet-up or tour date (Phase 4: `event`). */
export interface BrandEvent {
  id: string;
  title: string;
  place: string;
  startsAtMs: number;
  membersOnly: boolean;
}

/** One release on the economic calendar (gd-core `calendar_feed`, served by the hub in Phase 4). */
export interface NewsEvent {
  name: string;
  currency: string;
  importance: string;
  startsAtMs: number;
}

// ---- words, kept pure so they can be tested ---------------------------------

/** "Starts in 2 d 4 h", "Starts in 03:12:09", "Live now", "Ended". */
export function countdownWords(msLeft: number, durationMs: number): string {
  if (msLeft <= 0) return -msLeft < durationMs ? "Live now" : "Ended";
  const s = Math.floor(msLeft / 1000);
  const d = Math.floor(s / 86_400);
  const h = Math.floor((s % 86_400) / 3600);
  if (d > 0) return `Starts in ${d} d ${h} h`;
  const m = Math.floor((s % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, "0");
  return `Starts in ${two(h)}:${two(m)}:${two(s % 60)}`;
}

export const ALL = "All";

/** "All" then every currency in the list, alphabetically: the filter chips. */
export function currencies(events: NewsEvent[]): string[] {
  const set = new Set(events.map((e) => e.currency.trim().toUpperCase()).filter((c) => c.length > 0));
  return [ALL, ...[...set].sort()];
}

/** High-impact releases still to come for one currency chip, nearest first, at most `limit`. */
export function upcomingHigh(events: NewsEvent[], currency: string, now: number, limit: number): NewsEvent[] {
  return events
    .filter((e) => e.startsAtMs > now && e.importance.toLowerCase() === "high")
    .filter((e) => currency === ALL || e.currency.trim().toUpperCase() === currency)
    .sort((a, b) => a.startsAtMs - b.startsAtMs)
    .slice(0, limit);
}

/** "in 45m", "in 3h", "in 2d". */
export function away(msAway: number): string {
  const s = Math.max(0, Math.floor(msAway / 1000));
  if (s < 3600) return `in ${Math.max(1, Math.floor(s / 60))}m`;
  if (s < 86_400) return `in ${Math.floor(s / 3600)}h`;
  return `in ${Math.floor(s / 86_400)}d`;
}

/** "▲ +£24.57" / "▼ −£2.13" / "£0.00": money carries a sign and an arrow as well as its colour, in the account's currency. */
export function moneyWords(value: number, currency = ""): string {
  const text = formatMoney(value, currency, true);
  if (text.startsWith("+")) return `▲ ${text}`;
  if (text.startsWith("−")) return `▼ ${text}`;
  return text;
}

export function moneyTone(value: number): "up" | "down" | undefined {
  return value > 0.004 ? "up" : value < -0.004 ? "down" : undefined;
}

// ---- icons: simple strokes, drawn inline so the strict CSP needs nothing --------

const ICON_PATHS = {
  trades: "M5 7h14M5 12h14M5 17h9",
  signals: "M6 16V11a6 6 0 1 1 12 0v5l1.5 2h-15zM10 20h4",
  chart: "M4 18l5-6 4 3 7-9M4 4v16h16",
  journal: "M6 3h9l3 3v15H6zM9 9h6M9 13h6M9 17h3",
  news: "M4 5h13v14H6a2 2 0 0 1-2-2zM17 9h3v8a2 2 0 0 1-2 2M7 9h7M7 13h7M7 16h4",
  calls: "M3 7h12v10H3zM15 11l6-3v8l-6-3",
  traders: "M9 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM3 20c0-3 3-5 6-5s6 2 6 5M16 11a3 3 0 1 0 0-6M18 15c2 .5 3 2 3 5",
  events: "M4 6h16v14H4zM4 10h16M8 3v4M16 3v4",
  channels: "M9 4L7 20M17 4l-2 16M4 9h16M3 15h16",
  home: "M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5.5v-6.5h-5V21H4a1 1 0 0 1-1-1z",
  history: "M4 12a8 8 0 1 0 2.6-5.9M4 4v4h4M12 8v4l3 2",
  tune: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
  rules: "M12 3l7 3v5c0 5-3 8-7 10-4-2-7-5-7-10V6zM9 12l2 2 4-4",
  strategies: "M4 18h5v-6h6V6h5M17 3l3 3-3 3",
  scripts: "M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14",
  learn: "M2 9l10-5 10 5-10 5zM6 11.5V16c0 1.5 2.7 3 6 3s6-1.5 6-3v-4.5",
  admin: "M4 21V4h10v17M14 9h6v12M2 21h20M7 8h1M10 8h1M7 12h1M10 12h1M7 16h1M10 16h1M17 13v0M17 17v0",
  search: "M11 5a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM15.5 15.5L20 20",
  menu: "M4 7h16M4 12h16M4 17h16",
  settings: "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1",
} as const;

export type IconName = keyof typeof ICON_PATHS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" focusable="false">
      <path d={ICON_PATHS[name]} fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

// ---- components ---------------------------------------------------------------

/**
 * One section: an icon, a title in the display face, and content. A card
 * that leads somewhere is a link and ends in the accent chevron.
 */
export function SectionCard({ title, icon, to, wide = false, children }: { title: string; icon: IconName; to?: string | undefined; wide?: boolean; children: ReactNode }) {
  const head = (
    <div className="section-head">
      <span className="section-icon">
        <Icon name={icon} />
      </span>
      <h2 className="section-title">{title}</h2>
      {to && (
        <span className="chev" aria-hidden="true">
          ›
        </span>
      )}
    </div>
  );
  return (
    <section className={`section-card${wide ? " wide" : ""}${to ? " is-link" : ""}`} aria-label={title}>
      {to ? (
        <Link to={to} className="section-link" aria-label={`Open ${title}`}>
          {head}
        </Link>
      ) : (
        head
      )}
      <div className="section-body">{children}</div>
    </section>
  );
}

/** A section without enabled data. */
export function SectionUnavailable({ children }: { children: ReactNode }) {
  return (
    <div className="soon">
      <span className="soon-tag">Unavailable</span>
      <p className="muted small">{children}</p>
    </div>
  );
}

/** One figure with its label. Money passes `tone` and a value from `moneyWords`. */
export function StatTile({ label, value, caption, tone }: { label: string; value: string; caption?: string | undefined; tone?: "up" | "down" | undefined }) {
  return (
    <div className="stat">
      <dt className="stat-label">{label}</dt>
      <dd className={`stat-value${tone ? ` tone-${tone}` : ""}`}>{value}</dd>
      {caption && <dd className="stat-caption">{caption}</dd>}
    </div>
  );
}

/** Re-renders every second while mounted: a countdown ticks in place, never animates. */
export function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [active]);
  return now;
}

const WHEN = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/**
 * The next live call, counting down, with its reminder switch. The count is
 * against the hub's clock: `offsetMs` is how far it is ahead of this device.
 * With no session it says what will be here (`empty` once the brand has
 * live calls, Unavailable before).
 */
export function CountdownCard({
  session,
  onAlerts,
  wide = true,
  offsetMs = 0,
  to,
  empty,
}: {
  session: LiveSession | null;
  onAlerts?: ((on: boolean) => void) | undefined;
  wide?: boolean;
  offsetMs?: number;
  to?: string | undefined;
  empty?: ReactNode;
}) {
  const now = useNow(session !== null) + offsetMs;
  return (
    <SectionCard title="Live calls" icon="calls" wide={wide} to={to}>
      {session === null ? (
        empty !== undefined ? (
          <div className="muted small">{empty}</div>
        ) : (
          <SectionUnavailable>Live calls are not turned on for your brand yet.</SectionUnavailable>
        )
      ) : (
        <>
          <p className="item-title">{session.title}</p>
          <p className="muted small">
            With {session.host} · {WHEN.format(new Date(session.startsAtMs))}
          </p>
          {(() => {
            const words = countdownWords(session.startsAtMs - now, session.durationMinutes * 60_000);
            return (
              <>
                <p className="countdown" aria-live="off">
                  {words}
                </p>
                <div className="row-actions">
                  {onAlerts && (
                    <button type="button" className="chip" aria-pressed={session.alertsOn} onClick={() => onAlerts(!session.alertsOn)}>
                      {session.alertsOn ? "🔔 Alerts on" : "🔕 Alerts off"}
                    </button>
                  )}
                  {words === "Live now" && session.joinUrl && (
                    <a className="button primary" href={session.joinUrl} rel="noopener noreferrer" target="_blank">
                      Join the call
                    </a>
                  )}
                </div>
              </>
            );
          })()}
        </>
      )}
    </SectionCard>
  );
}

function initials(name: string): string {
  return (
    name
      .split(/\s+/)
      .filter((w) => w.length > 0)
      .slice(0, 2)
      .map((w) => w.charAt(0).toUpperCase())
      .join("") || "?"
  );
}

/** A trader: initials (or their picture), name, what they trade, a line about them, and Follow. */
export function ProfileCard({
  profile,
  onFollow,
  to,
  avatar,
}: {
  profile: TraderProfile;
  onFollow?: ((follow: boolean) => void) | undefined;
  to?: string | undefined;
  avatar?: string | null | undefined;
}) {
  return (
    <article className="profile">
      <div className="profile-head">
        {avatar ? (
          <img className="avatar" src={avatar} alt="" width={44} height={44} />
        ) : (
          <span className="avatar" aria-hidden="true">
            {initials(profile.name)}
          </span>
        )}
        <div>
          <p className="item-title">{to ? <Link to={to}>{profile.name}</Link> : profile.name}</p>
          {profile.specialisms.length > 0 && <p className="muted small">{profile.specialisms.join(" · ")}</p>}
        </div>
      </div>
      {profile.bio && <p className="small clamp-3">{profile.bio}</p>}
      {onFollow && (
        <button type="button" aria-pressed={profile.following} onClick={() => onFollow(!profile.following)}>
          {profile.following ? "✓ Following" : "Follow"}
        </button>
      )}
    </article>
  );
}

export function TradersCard({ profiles, to, empty }: { profiles: TraderProfile[] | null; to?: string | undefined; empty?: ReactNode }) {
  return (
    <SectionCard title="Traders" icon="traders" to={to}>
      {profiles === null || profiles.length === 0 ? (
        empty !== undefined ? (
          <div className="muted small">{empty}</div>
        ) : (
          <SectionUnavailable>Trader profiles are not turned on for your brand yet.</SectionUnavailable>
        )
      ) : (
        profiles.slice(0, 2).map((p) => <ProfileCard key={p.id} profile={p} to={to ? `${to}/${p.id}` : undefined} />)
      )}
    </SectionCard>
  );
}

const DAY = new Intl.DateTimeFormat("en-GB", { day: "numeric" });
const MONTH = new Intl.DateTimeFormat("en-GB", { month: "short" });
const AT = new Intl.DateTimeFormat("en-GB", { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** One event: a date block, what and where, and whether it is for members only. */
export function EventCard({ event, to }: { event: BrandEvent; to?: string | undefined }) {
  const date = new Date(event.startsAtMs);
  const body = (
    <>
      <span className="event-date" aria-hidden="true">
        <span className="event-day">{DAY.format(date)}</span>
        <span className="event-month">{MONTH.format(date)}</span>
      </span>
      <span className="event-text">
        <span className="item-title">{event.title}</span>
        <span className="muted small">
          {event.place} · {AT.format(date)}
        </span>
        {event.membersOnly && <span className="members-only">🔒 Members only</span>}
      </span>
      {to && (
        <span className="chev" aria-hidden="true">
          ›
        </span>
      )}
    </>
  );
  return to ? (
    <Link to={to} className="event" aria-label={`View event: ${event.title}`}>
      {body}
    </Link>
  ) : (
    <div className="event">{body}</div>
  );
}

export function EventsCard({ events, to, empty }: { events: BrandEvent[] | null; to?: string | undefined; empty?: ReactNode }) {
  return (
    <SectionCard title="Hubs & events" icon="events" wide to={to}>
      {events === null || events.length === 0 ? (
        empty !== undefined ? (
          <div className="muted small">{empty}</div>
        ) : (
          <SectionUnavailable>Events are not turned on for your brand yet.</SectionUnavailable>
        )
      ) : (
        events.slice(0, 3).map((e) => <EventCard key={e.id} event={e} to={to ? `${to}/${e.id}` : undefined} />)
      )}
    </SectionCard>
  );
}

/**
 * High-impact releases still to come, with a chip per currency. Importance is
 * said in words in the card, not by a coloured dot. With no calendar from
 * the hub yet, it says what will be here.
 */
export function NewsCard({ events, to }: { events: NewsEvent[] | null; to?: string | undefined }) {
  const [currency, setCurrency] = useState(ALL);
  const now = Date.now();
  if (events === null) {
    return (
      <SectionCard title="Market news" icon="news" wide>
        <SectionUnavailable>The economic calendar did not load. Open Calendar &amp; news to try again.</SectionUnavailable>
      </SectionCard>
    );
  }
  const upcoming = upcomingHigh(events, ALL, now, Number.MAX_SAFE_INTEGER);
  const choices = currencies(upcoming);
  const picked = choices.includes(currency) ? currency : ALL;
  const rows = upcomingHigh(events, picked, now, 4);
  return (
    <SectionCard title="Market news" icon="news" to={to} wide>
      <p className="muted small">High impact, still to come</p>
      {choices.length > 2 && (
        <div className="chips" role="group" aria-label="Currency">
          {choices.map((c) => (
            <button key={c} type="button" className="chip" aria-pressed={picked === c} onClick={() => setCurrency(c)}>
              {c}
            </button>
          ))}
        </div>
      )}
      {rows.length === 0 ? (
        <p className="muted small">{upcoming.length === 0 ? "No high-impact releases left on the calendar this week." : `Nothing high-impact left for ${picked} this week.`}</p>
      ) : (
        <ul className="news">
          {rows.map((e) => (
            <li key={`${e.currency}-${e.name}-${e.startsAtMs}`}>
              <span className="ccy">{e.currency.toUpperCase()}</span>
              <span className="news-name">{e.name}</span>
              <span className="muted small">{away(e.startsAtMs - now)}</span>
            </li>
          ))}
        </ul>
      )}
    </SectionCard>
  );
}
