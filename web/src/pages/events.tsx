// The brand's hubs and events: a calendar (month, week, list) of what is on,
// each event's one right booking action, and the member's calendar link.

import { useState } from "react";

import type { BrandEventFull, Place } from "../api/community";
import { hubPath } from "../api/hub-origin";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import {
  AGENDA_DAYS,
  agenda,
  agendaRange,
  applyFilters,
  bookingAction,
  doneWords,
  mapLink,
  markOf,
  MARK_GLYPH,
  monthGrid,
  monthRange,
  myBooking,
  NO_FILTERS,
  weekDays,
  weekRange,
  type BookingDoes,
  type Filters,
  type KindFilter,
} from "../community/calendar";
import { placesWords, placeWords, rsvpError } from "../community/words";
import { EventCard, type BrandEvent } from "../ui/sections";
import { ErrorNote, Loading, Notice, Page, useLoad, useSubmit } from "../ui/ui";
import { Gated, MembersOnly, when } from "./community";

/** The Home and list card's shape for an event. */
export function toCard(e: BrandEventFull): BrandEvent {
  return { id: String(e.id), title: e.title, place: e.kind === "online" ? "Online" : placeWords(e), startsAtMs: e.starts_ms, membersOnly: e.members_only };
}

function bookingWords(e: BrandEventFull): string {
  const b = myBooking(e);
  if (b === "booked") return e.capacity === null ? "✓ You are coming · " : "✓ You have a place · ";
  if (b === "waiting") return `○ Waiting list, number ${e.waiting_position ?? "?"} · `;
  return "";
}

function EventList({ events, empty }: { events: BrandEventFull[]; empty: string }) {
  if (events.length === 0) return <p className="muted">{empty}</p>;
  return (
    <ul className="list">
      {events.map((e) => (
        <li key={e.id} className="card">
          <EventCard event={toCard(e)} to={`/events/${e.id}`} />
          <p className="muted small">
            {bookingWords(e)}
            {placesWords(e)}
          </p>
        </li>
      ))}
    </ul>
  );
}

function PlaceRow({ p }: { p: Place }) {
  return (
    <li className="card">
      <p className="item-title">
        <Link to={`/hubs/${p.id}`}>{p.name}</Link>
      </p>
      <p className="muted small">
        {[p.city, p.upcoming ? `${p.upcoming} coming up` : "nothing scheduled"].filter(Boolean).join(" · ")}
      </p>
      {p.members_only && <MembersOnly />}
    </li>
  );
}

// ---- the calendar ------------------------------------------------------------------

type View = "month" | "week" | "agenda";

const VIEWS: { id: View; label: string }[] = [
  { id: "month", label: "Month" },
  { id: "week", label: "Week" },
  { id: "agenda", label: "List" },
];

const KINDS: { id: KindFilter; label: string }[] = [
  { id: "all", label: "All events" },
  { id: "in_person", label: "In person" },
  { id: "online", label: "Online" },
];

const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTH = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });
const DAY_TITLE = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
const SHORT_DAY = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const TIME = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

/** Save text the hub sent as a file the reader keeps. */
function saveFile(contents: string, name: string, type: string): void {
  const url = URL.createObjectURL(new Blob([contents], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** One event's mark: a shape and words, never colour alone. */
function Marks({ e }: { e: BrandEventFull }) {
  const m = markOf(e);
  return (
    <span className={`cal-mark cal-${m.booking}${m.cancelled ? " cal-cancelled" : ""}`} title={m.label}>
      {MARK_GLYPH[m.booking]}
      {m.online ? "◇" : ""}
    </span>
  );
}

function Legend() {
  return (
    <p className="muted small cal-legend">
      <span>
        <span className="cal-mark cal-booked" aria-hidden="true">●</span> You have a place
      </span>
      <span>
        <span className="cal-mark cal-waiting" aria-hidden="true">○</span> Waiting list
      </span>
      <span>
        <span className="cal-mark cal-open" aria-hidden="true">•</span> Open to book
      </span>
      <span>
        <span className="cal-mark" aria-hidden="true">◇</span> Online
      </span>
    </p>
  );
}

function EventLine({ e }: { e: BrandEventFull }) {
  return (
    <li className="card cal-line">
      <p className="item-title">
        <span aria-hidden="true">
          <Marks e={e} />
        </span>{" "}
        <Link to={`/events/${e.id}`}>{e.title}</Link>
      </p>
      <p className="muted small">
        {TIME.format(new Date(e.starts_ms))} · {e.kind === "online" ? "◇ Online" : placeWords(e)}
        {e.status === "cancelled" ? " · Cancelled" : ""}
      </p>
      <p className="small">
        {bookingWords(e)}
        {placesWords(e)}
      </p>
      {e.members_only && <MembersOnly />}
    </li>
  );
}

function DayList({ title, events, empty }: { title: string; events: BrandEventFull[]; empty: string }) {
  return (
    <section aria-label={title}>
      <h3 className="group-title">{title}</h3>
      {events.length === 0 ? (
        <p className="muted small">{empty}</p>
      ) : (
        <ul className="list">
          {events.map((e) => (
            <EventLine key={e.id} e={e} />
          ))}
        </ul>
      )}
    </section>
  );
}

function dayLabel(date: Date, today: boolean, count: number): string {
  const n = count === 0 ? "no events" : count === 1 ? "1 event" : `${count} events`;
  return `${DAY_TITLE.format(date)}${today ? ", today" : ""}: ${n}`;
}

function MonthView({ anchor, events, picked, onPick }: { anchor: Date; events: BrandEventFull[]; picked: string; onPick: (key: string) => void }) {
  const weeks = monthGrid(anchor.getFullYear(), anchor.getMonth(), events);
  const all = weeks.flat();
  const day = all.find((d) => d.key === picked) ?? all.find((d) => d.today) ?? all.find((d) => d.inMonth);
  return (
    <>
      <table className="cal-month" aria-label={MONTH.format(anchor)}>
        <thead>
          <tr>
            {WEEKDAYS.map((w) => (
              <th key={w} scope="col">
                {w}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {weeks.map((week) => (
            <tr key={week[0]?.key ?? ""}>
              {week.map((d) => (
                <td key={d.key} className={[d.inMonth ? "" : "cal-outside", d.today ? "cal-today" : ""].join(" ").trim() || undefined}>
                  <button type="button" aria-pressed={d.key === day?.key} aria-label={dayLabel(d.date, d.today, d.events.length)} onClick={() => onPick(d.key)}>
                    <span className="cal-date">{d.date.getDate()}</span>
                    <span className="cal-marks" aria-hidden="true">
                      {d.events.slice(0, 3).map((e) => (
                        <Marks key={e.id} e={e} />
                      ))}
                      {d.events.length > 3 && <span className="small">+{d.events.length - 3}</span>}
                    </span>
                  </button>
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      {day && <DayList title={DAY_TITLE.format(day.date)} events={day.events} empty="Nothing on this day. Pick a day with a mark to see its events." />}
    </>
  );
}

function WeekView({ anchor, events }: { anchor: Date; events: BrandEventFull[] }) {
  return (
    <div className="cal-week">
      {weekDays(anchor, events).map((d) => (
        <DayList key={d.key} title={`${DAY_TITLE.format(d.date)}${d.today ? " · Today" : ""}`} events={d.events} empty="Nothing on." />
      ))}
    </div>
  );
}

function AgendaView({ events }: { events: BrandEventFull[] }) {
  return (
    <>
      {agenda(events).map((g) => (
        <DayList key={g.key} title={DAY_TITLE.format(g.date)} events={g.events} empty="" />
      ))}
    </>
  );
}

function rangeFor(view: View, anchor: Date): { from: number; to: number } {
  if (view === "month") return monthRange(anchor.getFullYear(), anchor.getMonth());
  if (view === "week") return weekRange(anchor);
  return agendaRange(anchor.getTime());
}

function step(view: View, anchor: Date, by: number): Date {
  if (view === "month") return new Date(anchor.getFullYear(), anchor.getMonth() + by, 1);
  if (view === "week") return new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate() + 7 * by);
  return new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate() + AGENDA_DAYS * by);
}

function periodTitle(view: View, anchor: Date): string {
  if (view === "month") return MONTH.format(anchor);
  const { from, to } = rangeFor(view, anchor);
  return `${SHORT_DAY.format(new Date(from))} to ${SHORT_DAY.format(new Date(to - 1))}`;
}

function emptyWords(filters: Filters): string {
  if (filters.mine) return "You have no bookings in this time. Open an event and choose Book a place or I'm coming, and it shows here.";
  if (filters.kind === "online") return "No online events in this time. New ones appear here as soon as they are set.";
  if (filters.kind === "in_person") return "No in-person events in this time. New ones appear here as soon as they are set.";
  return "Nothing is scheduled in this time. New events appear here, and on Home, as soon as they are set.";
}

function Events() {
  const { community } = useApp();
  const [view, setView] = useState<View>("month");
  const [anchor, setAnchor] = useState(() => new Date());
  const [picked, setPicked] = useState("");
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const { from, to } = rangeFor(view, anchor);
  const [events] = useLoad(() => community.eventsBetween(from, to), [community, from, to]);
  const [hubs] = useLoad(() => community.hubs(), [community]);
  const shown = events.state === "ready" ? applyFilters(events.value.events, filters) : [];
  return (
    <Page title="Hubs & events" intro="Meet-ups at the brand's hubs, tour dates and online events. Book a place, or say you are coming.">
      <div className="toolbar">
        <div className="segmented" role="group" aria-label="Calendar view">
          {VIEWS.map((v) => (
            <button key={v.id} type="button" aria-pressed={view === v.id} onClick={() => setView(v.id)}>
              {view === v.id ? "✓ " : ""}
              {v.label}
            </button>
          ))}
        </div>
        <Link to="/events/mine">My bookings</Link>
      </div>
      <div className="toolbar">
        <div className="segmented" role="group" aria-label="Which events">
          {KINDS.map((k) => (
            <button key={k.id} type="button" aria-pressed={filters.kind === k.id} onClick={() => setFilters({ ...filters, kind: k.id })}>
              {filters.kind === k.id ? "✓ " : ""}
              {k.label}
            </button>
          ))}
        </div>
        <label>
          <input type="checkbox" checked={filters.mine} onChange={(e) => setFilters({ ...filters, mine: e.target.checked })} /> Only my bookings
        </label>
      </div>
      <div className="toolbar cal-period">
        <button type="button" onClick={() => setAnchor(step(view, anchor, -1))}>
          ‹ Earlier
        </button>
        <h2 className="cal-title">{periodTitle(view, anchor)}</h2>
        <button type="button" onClick={() => setAnchor(step(view, anchor, 1))}>
          Later ›
        </button>
        <button
          type="button"
          onClick={() => {
            setAnchor(new Date());
            setPicked("");
          }}
        >
          Today
        </button>
      </div>
      <Legend />
      {events.state === "loading" && <Loading what="the events" />}
      {events.state === "failed" && <ErrorNote message={events.message} />}
      {events.state === "ready" && (
        <>
          {shown.length === 0 && <p className="muted">{emptyWords(filters)}</p>}
          {view === "month" && <MonthView anchor={anchor} events={shown} picked={picked} onPick={setPicked} />}
          {view === "week" && <WeekView anchor={anchor} events={shown} />}
          {view === "agenda" && <AgendaView events={shown} />}
        </>
      )}
      <CalendarFeedPanel />
      <h2 className="group-title">Hubs</h2>
      {hubs.state === "loading" && <Loading what="the hubs" />}
      {hubs.state === "failed" && <ErrorNote message={hubs.message} />}
      {hubs.state === "ready" &&
        (hubs.value.hubs.length === 0 ? (
          <p className="muted">No hubs yet. Each one appears here with its city and what is on there.</p>
        ) : (
          <ul className="list">
            {hubs.value.hubs.map((p) => (
              <PlaceRow key={p.id} p={p} />
            ))}
          </ul>
        ))}
    </Page>
  );
}

export function EventsPage() {
  return (
    <Gated name="hubs_and_events" title="Hubs & events">
      <Events />
    </Gated>
  );
}

/** The private link a calendar app subscribes to: the member's bookings, kept up to date. */
function CalendarFeedPanel() {
  const { community } = useApp();
  const [feed, reload] = useLoad(() => community.calendarFeed(), [community]);
  const [made, setMade] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const make = useSubmit(async () => {
    const f = await community.newCalendarFeed();
    if (f.path) setMade(new URL(hubPath(f.path), window.location.href).href);
    setCopied(false);
    reload();
  });
  const stop = useSubmit(async () => {
    await community.stopCalendarFeed();
    setMade(null);
    reload();
  });
  const active = feed.state === "ready" && feed.value.active;
  const webcal = made ? made.replace(/^https?:\/\//, "webcal://") : null;
  return (
    <details className="card cal-feed">
      <summary>Put my bookings in my calendar app</summary>
      <p className="small">
        A private link your phone, Google Calendar or Outlook subscribes to. Your bookings appear there and stay up to date, including changes and cancellations.
      </p>
      {feed.state === "failed" && <ErrorNote message={feed.message} />}
      {made && webcal && (
        <div className="stack">
          <p>
            <a href={webcal}>Subscribe on this device</a>
          </p>
          <label className="field">
            Link for Google Calendar or Outlook (Add calendar, From URL)
            <input readOnly value={made} onFocus={(e) => e.currentTarget.select()} />
          </label>
          <button
            type="button"
            onClick={() => {
              void navigator.clipboard?.writeText(made).then(
                () => setCopied(true),
                () => setCopied(false),
              );
            }}
          >
            {copied ? "✓ Copied" : "Copy link"}
          </button>
          <p className="muted small">Keep this link to yourself: anyone with it sees your bookings. It is shown only now; make a new one if you lose it.</p>
        </div>
      )}
      {!made && active && <p className="small">✓ Your calendar link is on. Make a new link to see it again; the old one then stops working.</p>}
      <div className="toolbar">
        <button type="button" className={active ? undefined : "primary"} disabled={make.busy} onClick={() => make.submit()}>
          {make.busy ? "Making your link…" : active ? "Make a new link" : "Make my calendar link"}
        </button>
        {active && (
          <button type="button" className="danger-outline" disabled={stop.busy} onClick={() => stop.submit()}>
            {stop.busy ? "Turning off…" : "Turn off my calendar link"}
          </button>
        )}
      </div>
      <ErrorNote message={make.error ?? stop.error} />
    </details>
  );
}

// ---- one event ----------------------------------------------------------------------

function Booking({ event, onChange }: { event: BrandEventFull; onChange: (e: BrandEventFull) => void }) {
  const { community } = useApp();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const action = bookingAction(event, Date.now());
  const run = (does: BookingDoes) => {
    setBusy(true);
    setError(null);
    setDone(null);
    setConfirming(false);
    const call = does === "cancel" || does === "leave" ? community.unrsvp(event.id) : community.rsvp(event.id, does === "waitlist");
    call
      .then((next) => {
        onChange(next);
        setDone(doneWords(does, next));
      })
      .catch((e: unknown) => {
        setError(rsvpError(e));
        // The last place may have gone while the page was open: read it again so the right action shows.
        community.event(event.id).then(onChange, () => undefined);
      })
      .finally(() => setBusy(false));
  };
  const b = action.button;
  return (
    <div className="stack">
      {action.note && <p>{action.note}</p>}
      {action.joinUrl && (
        <p>
          <a href={action.joinUrl} target="_blank" rel="noopener noreferrer">
            Join online
          </a>
        </p>
      )}
      {b && b.does === "cancel" && !confirming && (
        <button type="button" className="danger-outline" disabled={busy} onClick={() => setConfirming(true)}>
          {b.label}
        </button>
      )}
      {b && b.does === "cancel" && confirming && (
        <div className="card" role="group" aria-label="Cancel my booking?">
          <p>Cancel your booking?{event.capacity !== null ? " Your place goes to the next person waiting." : ""}</p>
          <div className="toolbar">
            <button type="button" className="danger-outline" disabled={busy} onClick={() => run("cancel")}>
              {busy ? "Cancelling…" : "Cancel my booking"}
            </button>
            <button type="button" onClick={() => setConfirming(false)}>
              Keep my place
            </button>
          </div>
        </div>
      )}
      {b && b.does !== "cancel" && (
        <button type="button" className={b.does === "leave" ? "danger-outline" : "primary"} disabled={busy} onClick={() => run(b.does)}>
          {busy ? (b.does === "leave" ? "Leaving…" : "Booking…") : b.label}
        </button>
      )}
      <ErrorNote message={error} />
      {done && <Notice>{done}</Notice>}
    </div>
  );
}

function AddToCalendar({ event }: { event: BrandEventFull }) {
  const { community } = useApp();
  const task = useSubmit(async () => {
    const ics = await community.eventIcs(event.id);
    const name = event.title.replace(/[^A-Za-z0-9 -]+/g, "").trim().replace(/\s+/g, "-").slice(0, 60) || "event";
    saveFile(ics, `${name}.ics`, "text/calendar;charset=utf-8");
  });
  return (
    <>
      <button type="button" disabled={task.busy} onClick={() => task.submit()}>
        {task.busy ? "Getting the file…" : "Add to my calendar"}
      </button>
      <ErrorNote message={task.error} />
    </>
  );
}

function EventBody({ id }: { id: number }) {
  const { community } = useApp();
  const [loaded] = useLoad(() => community.event(id), [community, id]);
  const [event, setEvent] = useState<BrandEventFull | null>(null);
  if (loaded.state === "loading") return <Loading what="this event" />;
  if (loaded.state === "failed")
    return (
      <Page title="Event">
        <ErrorNote message={loaded.message} />
        <Link to="/events">All events</Link>
      </Page>
    );
  const e = event ?? loaded.value;
  const map = mapLink(e);
  return (
    <Page title={e.title} intro={`${when(e.starts_ms)}${e.ends_ms ? ` to ${when(e.ends_ms)}` : ""}`}>
      <p>
        <Link to="/events">All events</Link>
      </p>
      <Booking event={e} onChange={setEvent} />
      <dl className="stats">
        <div>
          <dt>Where</dt>
          <dd className="small">{e.kind === "online" ? "◇ Online. The join link shows here once you have a place." : placeWords(e)}</dd>
        </div>
        <div>
          <dt>Places</dt>
          <dd className="small">
            {placesWords(e)}
            {e.waiting > 0 ? ` · ${e.waiting} waiting` : ""}
          </dd>
        </div>
      </dl>
      {e.hub && (
        <p className="small">
          At <Link to={`/hubs/${e.hub.id}`}>{e.hub.name}</Link>
          {e.hub.city ? `, ${e.hub.city}` : ""}
          {e.hub.address && !e.locked ? ` · ${e.hub.address}` : ""}
        </p>
      )}
      {e.repeat_every && <p className="small muted">Repeats every {e.repeat_every}. Each date is booked on its own.</p>}
      {e.members_only && !e.locked && (
        <p>
          <MembersOnly />
        </p>
      )}
      {e.description && <p className="note-text">{e.description}</p>}
      <div className="toolbar">
        {e.status !== "cancelled" && <AddToCalendar event={e} />}
        {map && (
          <a href={map} target="_blank" rel="noopener noreferrer">
            Open in maps
          </a>
        )}
      </div>
    </Page>
  );
}

export function EventPage({ id }: { id: number }) {
  return (
    <Gated name="hubs_and_events" title="Event">
      <EventBody id={id} />
    </Gated>
  );
}

// ---- a hub, and my bookings -----------------------------------------------------------

function PlaceBody({ id }: { id: number }) {
  const { community } = useApp();
  const [loaded] = useLoad(() => community.place(id), [community, id]);
  if (loaded.state === "loading") return <Loading what="this hub" />;
  if (loaded.state === "failed")
    return (
      <Page title="Hub">
        <ErrorNote message={loaded.message} />
        <Link to="/events">All hubs and events</Link>
      </Page>
    );
  const { hub, events } = loaded.value;
  return (
    <Page title={hub.name} intro={[hub.city, hub.address].filter(Boolean).join(" · ") || undefined}>
      <p>
        <Link to="/events">All hubs and events</Link>
      </p>
      {hub.locked && (
        <p>
          <MembersOnly /> The address is shown to members.
        </p>
      )}
      {hub.description && <p className="note-text">{hub.description}</p>}
      <h2 className="group-title">Coming up here</h2>
      <EventList events={events} empty="Nothing is scheduled at this hub yet." />
    </Page>
  );
}

export function PlacePage({ id }: { id: number }) {
  return (
    <Gated name="hubs_and_events" title="Hub">
      <PlaceBody id={id} />
    </Gated>
  );
}

function Mine() {
  const { community } = useApp();
  const [events] = useLoad(() => community.myRsvps(), [community]);
  return (
    <Page title="My bookings" intro="Events you have a place on or are waiting for.">
      <p>
        <Link to="/events">All hubs and events</Link>
      </p>
      {events.state === "loading" && <Loading what="your bookings" />}
      {events.state === "failed" && <ErrorNote message={events.message} />}
      {events.state === "ready" && <EventList events={events.value} empty="You have no bookings yet. Open an event and choose Book a place or I'm coming, and it shows here." />}
    </Page>
  );
}

export function MyRsvpsPage() {
  return (
    <Gated name="hubs_and_events" title="My bookings">
      <Mine />
    </Gated>
  );
}
