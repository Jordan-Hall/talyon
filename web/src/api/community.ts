// The journal, live calls, hubs and events, and traders (docs/HUB.md,
// "Journal, live calls, hubs and events, traders"). Each part is behind its
// own brand switch; while it is off every route here answers 404.

import { array, bool, type Decoder, type Infer, nullable, num, object, str, unknownValue, withDefault } from "./decode";
import { seg } from "./http";
import type { Hub } from "./hub";

const text = withDefault(str, "");
const count = withDefault(num, 0);
const maybe = nullable(num);
const words = withDefault(array(str), []);
const ok: Decoder<unknown> = unknownValue;

// ---- journal -----------------------------------------------------------------

export const journalImageDecoder = object({
  id: num,
  content_type: text,
  size: count,
  url: str,
  created_ms: count,
});
export type JournalImage = Infer<typeof journalImageDecoder>;

export const RESULTS = ["win", "loss", "breakeven"] as const;

/** One deal of a synced trade, for replaying it (`type`: in, partial or out). */
export const journalDealDecoder = object({
  time_ms: num,
  volume: count,
  price: num,
  type: str,
  comment: text,
});
export type JournalDeal = Infer<typeof journalDealDecoder>;

export const journalEntryDecoder = object({
  id: num,
  source: text,
  account: maybe,
  ticket: maybe,
  symbol: text,
  side: text,
  lots: maybe,
  open_price: maybe,
  close_price: maybe,
  stop_loss: maybe,
  take_profit: maybe,
  opened_ms: count,
  closed_ms: maybe,
  profit: maybe,
  comment: text,
  origin: text,
  setup: text,
  result: text,
  result_set: withDefault(bool, false),
  r: maybe,
  mindset_before: maybe,
  mindset_after: maybe,
  emotions: words,
  notes: text,
  tags: words,
  images: withDefault(array(journalImageDecoder), []),
  /** The opening order's comment (a signal's tag); blank from older apps. */
  open_comment: text,
  /** The trade's deals, oldest first: only on one entry read by id. */
  deals: withDefault(array(journalDealDecoder), []),
  created_ms: count,
  updated_ms: count,
});
export type JournalEntry = Infer<typeof journalEntryDecoder>;

const pageMarkDecoder = object({ before_ms: num, before_id: num });
export type PageMark = Infer<typeof pageMarkDecoder>;

export const journalPageDecoder = object({
  entries: array(journalEntryDecoder),
  next: nullable(pageMarkDecoder),
});
export type JournalPage = Infer<typeof journalPageDecoder>;

const tally = { trades: count, wins: count, losses: count, net: count, win_rate: maybe };
export const bySetupDecoder = object({ setup: text, ...tally });
export const byTagDecoder = object({ tag: text, ...tally });
export const byDayDecoder = object({ day: text, ...tally });
/** One row of a breakdown, whichever it is by. */
export interface Tally {
  trades: number;
  wins: number;
  losses: number;
  net: number;
  win_rate: number | null;
}

export const equityPointDecoder = object({ t: num, balance: num, entry_id: count });
export type EquityPoint = Infer<typeof equityPointDecoder>;

export const journalSummaryDecoder = object({
  account: maybe,
  currencies: words,
  starting_balance: maybe,
  balance: maybe,
  trades: count,
  open: count,
  wins: count,
  losses: count,
  breakeven: count,
  win_rate: maybe,
  net: count,
  gross_win: count,
  gross_loss: count,
  profit_factor: maybe,
  average_win: maybe,
  average_loss: maybe,
  best: maybe,
  worst: maybe,
  average_r: maybe,
  r_trades: count,
  mindset: withDefault(object({ before: maybe, after: maybe }), { before: null, after: null }),
  by_setup: withDefault(array(bySetupDecoder), []),
  by_tag: withDefault(array(byTagDecoder), []),
  by_day: withDefault(array(byDayDecoder), []),
  equity: withDefault(array(equityPointDecoder), []),
});
export type JournalSummary = Infer<typeof journalSummaryDecoder>;

export const journalAccountDecoder = object({
  account: num,
  starting_balance: num,
  currency: text,
  updated_ms: count,
});
export type JournalAccount = Infer<typeof journalAccountDecoder>;

export const personDecoder = object({ id: num, name: text });
export type Person = Infer<typeof personDecoder>;

export const sharesDecoder = object({
  shared_with: withDefault(array(personDecoder), []),
  shared_to_me: withDefault(array(personDecoder), []),
});
export type Shares = Infer<typeof sharesDecoder>;

export const sharedJournalDecoder = object({
  owner: personDecoder,
  accounts: withDefault(array(journalAccountDecoder), []),
  entries: withDefault(array(journalEntryDecoder), []),
  summary: journalSummaryDecoder,
});
export type SharedJournal = Infer<typeof sharedJournalDecoder>;

export interface JournalFilter {
  account?: number | undefined;
  setup?: string | undefined;
  tag?: string | undefined;
  source?: "trade" | "manual" | undefined;
}

/** A trade logged by hand (`POST /v1/me/journal`). */
export interface NewEntry {
  symbol: string;
  side: "buy" | "sell";
  opened_ms: number;
  account?: number;
  lots?: number;
  open_price?: number;
  close_price?: number;
  stop_loss?: number;
  take_profit?: number;
  closed_ms?: number;
  profit?: number;
  setup?: string;
  result?: string;
  mindset_before?: number;
  mindset_after?: number;
  emotions?: string[];
  notes?: string;
  tags?: string[];
}

/** Minutes east of UTC, as the hub's `tz` wants it. JavaScript counts minutes west. */
export function tzMinutes(date: Date = new Date()): number {
  return -date.getTimezoneOffset() || 0;
}

function query(params: Record<string, string | number | undefined>): string {
  const parts = Object.entries(params)
    .filter((kv): kv is [string, string | number] => kv[1] !== undefined && kv[1] !== "")
    .map(([k, v]) => `${k}=${seg(v)}`);
  return parts.length ? `?${parts.join("&")}` : "";
}

// ---- live calls ----------------------------------------------------------------

export const liveCallDecoder = object({
  id: num,
  title: text,
  description: text,
  educator: nullable(personDecoder),
  starts_ms: num,
  duration_min: count,
  ends_ms: count,
  members_only: withDefault(bool, false),
  status: withDefault(str, "scheduled"),
  entitled: withDefault(bool, false),
  join_url: nullable(str),
  recording_url: nullable(str),
  updated_ms: count,
});
export type LiveCall = Infer<typeof liveCallDecoder>;

export const liveNextDecoder = object({
  session: nullable(liveCallDecoder),
  alerts: withDefault(bool, false),
  now_ms: num,
});
export type LiveNext = Infer<typeof liveNextDecoder>;

export const liveAlertsDecoder = object({ on: bool, leads_min: withDefault(array(num), []) });

// ---- hubs and events -------------------------------------------------------------

export const placeDecoder = object({
  id: num,
  name: text,
  city: text,
  address: text,
  description: text,
  members_only: withDefault(bool, false),
  locked: withDefault(bool, false),
  upcoming: count,
});
export type Place = Infer<typeof placeDecoder>;

export const EVENT_KINDS = ["in_person", "online"] as const;
export type EventKind = (typeof EVENT_KINDS)[number];
export type MyBooking = "booked" | "waiting";

const kindDecoder: Decoder<EventKind> = (v) => (v === "online" ? "online" : "in_person");
const myBookingDecoder: Decoder<MyBooking | null> = (v, path) => {
  if (v === null || v === undefined) return null;
  const s = str(v, path);
  return s === "booked" || s === "waiting" ? s : null;
};
const repeatDecoder: Decoder<"week" | "month" | null> = (v) => (v === "week" || v === "month" ? v : null);

export const eventDecoder = object({
  id: num,
  title: text,
  description: text,
  /** In person (at a hub or a place) or online (a join link for those booked). */
  kind: withDefault(kindDecoder, "in_person"),
  location: text,
  hub: nullable(object({ id: num, name: text, city: text, address: text })),
  starts_ms: num,
  ends_ms: count,
  capacity: maybe,
  /** Places booked. */
  going: count,
  spots_left: maybe,
  /** People on the waiting list. */
  waiting: count,
  members_only: withDefault(bool, false),
  locked: withDefault(bool, false),
  status: withDefault(str, "scheduled"),
  /** The viewer is booked (older hubs send only this). */
  rsvp: withDefault(bool, false),
  my_booking: withDefault(myBookingDecoder, null),
  waiting_position: withDefault(maybe, null),
  attended: withDefault(bool, false),
  /** Only when the viewer is booked on an online event. */
  join_url: withDefault(nullable(str), null),
  cutoff_min: withDefault(maybe, null),
  booking_closes_ms: withDefault(maybe, null),
  booking_open: withDefault(bool, true),
  series_id: withDefault(maybe, null),
  repeat_every: withDefault(repeatDecoder, null),
  updated_ms: count,
});
export type BrandEventFull = Infer<typeof eventDecoder>;

export const calendarFeedDecoder = object({
  active: withDefault(bool, false),
  created_ms: withDefault(maybe, null),
  /** Only when a new link was just made: `/v1/calendar/<secret>.ics`. */
  path: withDefault(nullable(str), null),
});
export type CalendarFeed = Infer<typeof calendarFeedDecoder>;

// ---- traders -----------------------------------------------------------------------

export const PATH_KINDS = ["course", "lesson", "link", "note"] as const;
export type PathKind = (typeof PATH_KINDS)[number];

export const pathItemDecoder = object({
  kind: (v, p): PathKind => {
    const k = str(v, p);
    return (PATH_KINDS as readonly string[]).includes(k) ? (k as PathKind) : "note";
  },
  title: text,
  url: text,
  course_id: text,
  note: text,
});
export type PathItem = Infer<typeof pathItemDecoder>;

export const traderCardDecoder = object({
  id: num,
  name: text,
  headline: text,
  specialities: words,
  avatar_url: nullable(str),
  followers: count,
  following: withDefault(bool, false),
});
export type TraderCard = Infer<typeof traderCardDecoder>;

export const traderDecoder = object({
  id: num,
  name: text,
  headline: text,
  specialities: words,
  avatar_url: nullable(str),
  followers: count,
  following: withDefault(bool, false),
  bio: text,
  learning_notes: text,
  path: withDefault(array(pathItemDecoder), []),
  updated_ms: count,
});
export type Trader = Infer<typeof traderDecoder>;

export const editableProfileDecoder = object({
  id: num,
  name: text,
  provider: withDefault(bool, false),
  listed: withDefault(bool, false),
  headline: text,
  bio: text,
  specialities: words,
  learning_notes: text,
  avatar_url: nullable(str),
  path: withDefault(array(pathItemDecoder), []),
  updated_ms: count,
});
export type EditableProfile = Infer<typeof editableProfileDecoder>;

export interface ProfilePatch {
  headline?: string;
  bio?: string;
  specialities?: string[];
  learning_notes?: string;
  path?: PathItem[];
}

// ---- the calls -----------------------------------------------------------------------

export class Community {
  constructor(private readonly hub: Hub) {}

  // Journal.

  async journal(filter: JournalFilter, before: PageMark | null, limit = 50): Promise<JournalPage> {
    // A trade belongs to the day it closed.
    const q = query({ ...filter, by: "closed", before_ms: before?.before_ms, before_id: before?.before_id, limit });
    return this.hub.call(`/v1/me/journal${q}`, journalPageDecoder);
  }

  async journalSummary(filter: JournalFilter = {}, tz = tzMinutes()): Promise<JournalSummary> {
    return (await this.hub.call(`/v1/me/journal/summary${query({ ...filter, tz })}`, object({ summary: journalSummaryDecoder }))).summary;
  }

  async entry(id: number): Promise<JournalEntry> {
    return (await this.hub.call(`/v1/me/journal/${seg(id)}`, object({ entry: journalEntryDecoder }))).entry;
  }

  async logTrade(entry: NewEntry): Promise<JournalEntry> {
    return (await this.hub.call("/v1/me/journal", object({ entry: journalEntryDecoder }), { method: "POST", body: { ...entry, origin: "manual" } })).entry;
  }

  async changeEntry(id: number, patch: Record<string, unknown>): Promise<JournalEntry> {
    return (await this.hub.call(`/v1/me/journal/${seg(id)}`, object({ entry: journalEntryDecoder }), { method: "PATCH", body: patch })).entry;
  }

  async deleteEntry(id: number): Promise<void> {
    await this.hub.call(`/v1/me/journal/${seg(id)}`, ok, { method: "DELETE" });
  }

  async addImage(id: number, file: Blob): Promise<JournalImage> {
    return (await this.hub.upload(`/v1/me/journal/${seg(id)}/images`, object({ image: journalImageDecoder }), file)).image;
  }

  async removeImage(image: number): Promise<void> {
    await this.hub.call(`/v1/me/journal/images/${seg(image)}`, ok, { method: "DELETE" });
  }

  async journalAccounts(): Promise<JournalAccount[]> {
    return (await this.hub.call("/v1/me/journal/accounts", object({ accounts: array(journalAccountDecoder) }))).accounts;
  }

  async setBalance(account: number, startingBalance: number, currency: string): Promise<void> {
    const body: Record<string, unknown> = { starting_balance: startingBalance };
    if (currency.trim()) body.currency = currency.trim().toUpperCase();
    await this.hub.call(`/v1/me/journal/accounts/${seg(account)}`, ok, { method: "PUT", body });
  }

  async removeBalance(account: number): Promise<void> {
    await this.hub.call(`/v1/me/journal/accounts/${seg(account)}`, ok, { method: "DELETE" });
  }

  shares(): Promise<Shares> {
    return this.hub.call("/v1/me/journal/shares", sharesDecoder);
  }

  async share(user: number): Promise<void> {
    await this.hub.call(`/v1/me/journal/shares/${seg(user)}`, ok, { method: "PUT", body: {} });
  }

  async unshare(user: number): Promise<void> {
    await this.hub.call(`/v1/me/journal/shares/${seg(user)}`, ok, { method: "DELETE" });
  }

  sharedJournal(owner: number, tz = tzMinutes()): Promise<SharedJournal> {
    return this.hub.call(`/v1/journals/${seg(owner)}${query({ tz, limit: 100, by: "closed" })}`, sharedJournalDecoder);
  }

  // Live calls.

  async liveCalls(past = false): Promise<LiveCall[]> {
    return (await this.hub.call(`/v1/live-calls${past ? "?past=true" : ""}`, object({ sessions: array(liveCallDecoder) }))).sessions;
  }

  nextLiveCall(): Promise<LiveNext> {
    return this.hub.call("/v1/live-calls/next", liveNextDecoder);
  }

  async liveCall(id: number): Promise<LiveCall> {
    return (await this.hub.call(`/v1/live-calls/${seg(id)}`, object({ session: liveCallDecoder }))).session;
  }

  async liveAlerts(): Promise<boolean> {
    return (await this.hub.call("/v1/me/live-alerts", liveAlertsDecoder)).on;
  }

  async setLiveAlerts(on: boolean): Promise<boolean> {
    return (await this.hub.call("/v1/me/live-alerts", liveAlertsDecoder, { method: "PUT", body: { on } })).on;
  }

  // Hubs and events.

  hubs(): Promise<{ hubs: Place[]; member: boolean }> {
    return this.hub.call("/v1/hubs", object({ hubs: array(placeDecoder), member: withDefault(bool, false) }));
  }

  place(id: number): Promise<{ hub: Place; events: BrandEventFull[] }> {
    return this.hub.call(`/v1/hubs/${seg(id)}`, object({ hub: placeDecoder, events: withDefault(array(eventDecoder), []) }));
  }

  events(past = false): Promise<{ events: BrandEventFull[]; member: boolean }> {
    return this.hub.call(`/v1/events${past ? "?past=true" : ""}`, object({ events: array(eventDecoder), member: withDefault(bool, false) }));
  }

  async nextEvent(): Promise<BrandEventFull | null> {
    return (await this.hub.call("/v1/events/next", object({ event: nullable(eventDecoder) }))).event;
  }

  async event(id: number): Promise<BrandEventFull> {
    return (await this.hub.call(`/v1/events/${seg(id)}`, object({ event: eventDecoder }))).event;
  }

  /** Events overlapping [fromMs, toMs), soonest first: what a calendar page shows. */
  async eventsBetween(fromMs: number, toMs: number): Promise<{ events: BrandEventFull[]; member: boolean }> {
    return this.hub.call(
      `/v1/events${query({ from_ms: Math.floor(fromMs), to_ms: Math.ceil(toMs), limit: 200 })}`,
      object({ events: array(eventDecoder), member: withDefault(bool, false) }),
    );
  }

  /** Book a place, or say "I'm coming". With `waitlist`, a full event puts the member on its waiting list. */
  async rsvp(id: number, waitlist = false): Promise<BrandEventFull> {
    const q = waitlist ? "?waitlist=true" : "";
    return (await this.hub.call(`/v1/events/${seg(id)}/rsvp${q}`, object({ event: eventDecoder }), { method: "PUT", body: {} })).event;
  }

  /** Cancel a booking or leave the waiting list. Older hubs answer only `{rsvp: false}`, so the event is then read again. */
  async unrsvp(id: number): Promise<BrandEventFull> {
    const reply = await this.hub.call(`/v1/events/${seg(id)}/rsvp`, object({ event: withDefault(nullable(eventDecoder), null) }), { method: "DELETE" });
    return reply.event ?? this.event(id);
  }

  /** One event as an .ics file, for "Add to my calendar". */
  eventIcs(id: number): Promise<string> {
    return this.hub.text(`/v1/events/${seg(id)}/ics`, "text/calendar");
  }

  calendarFeed(): Promise<CalendarFeed> {
    return this.hub.call("/v1/me/calendar-feed", calendarFeedDecoder);
  }

  /** A new private calendar link; the old one stops working. */
  newCalendarFeed(): Promise<CalendarFeed> {
    return this.hub.call("/v1/me/calendar-feed", calendarFeedDecoder, { method: "POST", body: {} });
  }

  async stopCalendarFeed(): Promise<void> {
    await this.hub.call("/v1/me/calendar-feed", ok, { method: "DELETE" });
  }

  async myRsvps(): Promise<BrandEventFull[]> {
    return (await this.hub.call("/v1/me/rsvps", object({ events: array(eventDecoder) }))).events;
  }

  // Traders.

  async traders(): Promise<TraderCard[]> {
    return (await this.hub.call("/v1/traders", object({ traders: array(traderCardDecoder) }))).traders;
  }

  async trader(id: number): Promise<Trader> {
    return (await this.hub.call(`/v1/traders/${seg(id)}`, object({ trader: traderDecoder }))).trader;
  }

  async follow(user: number, on: boolean): Promise<void> {
    await this.hub.call(`/v1/follows/${seg(user)}`, ok, on ? { method: "PUT", body: {} } : { method: "DELETE" });
  }

  async myProfile(): Promise<EditableProfile> {
    return (await this.hub.call("/v1/me/trader-profile", object({ profile: editableProfileDecoder }))).profile;
  }

  async saveProfile(patch: ProfilePatch): Promise<EditableProfile> {
    return (await this.hub.call("/v1/me/trader-profile", object({ profile: editableProfileDecoder }), { method: "PATCH", body: patch })).profile;
  }

  async setAvatar(file: Blob): Promise<void> {
    await this.hub.upload("/v1/me/trader-profile/avatar", ok, file, "PUT");
  }

  async removeAvatar(): Promise<void> {
    await this.hub.call("/v1/me/trader-profile/avatar", ok, { method: "DELETE" });
  }

  /** Members who share charts: the only list of fellow members the hub gives a member. */
  async providers(): Promise<Person[]> {
    return (await this.hub.call("/v1/providers", object({ providers: array(personDecoder) }))).providers;
  }

  image(path: string): Promise<string> {
    return this.hub.image(path);
  }
}
