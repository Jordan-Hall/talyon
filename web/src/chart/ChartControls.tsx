// What is on the chart, and how it is laid out: the legend, the row of
// switches, the Layout sheet, adding a script or study, and a script's settings.
import { Link } from "../app/router";
import { useEffect, useId, useState, type ReactNode } from "react";

import type { Side } from "./chartOrder";
import type { Shown } from "./liveChart";
import { NEEDS_RANGE } from "./liveChart";

const PATHS = {
  eye: "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM9 12a3 3 0 1 0 6 0 3 3 0 0 0-6 0",
  eyeOff: "M3 3l18 18M6 7c-3 2-4 5-4 5s4 7 10 7c2 0 3-.4 4.5-1.2M10 5.2C16 4 22 12 22 12s-.8 1.5-2.3 3.2",
  gear: "M4 7h10M18 7h2M4 17h2M10 17h10M14 5v4M8 15v4",
  box: "M4 4h16v16H4zM4 13h16",
  remove: "M6 6l12 12M18 6L6 18",
} as const;
const Mark = ({ name }: { readonly name: keyof typeof PATHS }) => (
  <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <path d={PATHS[name]} />
  </svg>
);

export interface LegendRow {
  key: string;
  name: string;
  /** Its value under the crosshair, or why it is not drawn. */
  value?: string | undefined;
  /** The class that gives it its line's colour. */
  tone?: string | undefined;
  script?: boolean;
  hidden: boolean;
  problem?: string | undefined;
  /** For one that has its own pane: whether it is on the candles instead. */
  boxed?: boolean | undefined;
  onPlace?: (() => void) | undefined;
  onHide: () => void;
  onSettings?: (() => void) | undefined;
  onRemove?: (() => void) | undefined;
}

/** Everything drawn on the chart, each with its own controls. */
export function ChartLegend({ rows, open, onOpen, onAdd }: {
  readonly rows: LegendRow[];
  readonly open: boolean;
  readonly onOpen: (open: boolean) => void;
  readonly onAdd: () => void;
}) {
  const id = useId();
  const problems = rows.filter((r) => r.problem).length;
  const act = (icon: keyof typeof PATHS, label: string, run: () => void) => (
    <button type="button" className="uc-lg-act" aria-label={label} title={label} onClick={run}>
      <Mark name={icon} />
    </button>
  );
  return (
    <div className="uc-lg">
      <button type="button" className="uc-lg-head" aria-expanded={open} aria-controls={id} onClick={() => onOpen(!open)}>
        {rows.length === 0 ? "Nothing added" : `${rows.length} on the chart`}
        {problems > 0 && !open ? `, ▲ ${problems} not drawn` : ""} <span aria-hidden="true">{open ? "▴" : "▾"}</span>
      </button>
      {open && (
        <div id={id} className="uc-lg-body">
          <ul aria-label="On the chart">
            {rows.map((r) => (
              <li key={r.key} className={r.hidden ? "is-hidden" : undefined}>
                <span className={`uc-lg-name ${r.tone ?? ""}`}>
                  {r.name}
                  {r.script && <em>script</em>}
                  {!r.hidden && r.value ? <span className="uc-lg-value">{r.value}</span> : null}
                  {!r.hidden && r.problem ? <span className="uc-lg-problem" role="status">▲ {r.problem}</span> : null}
                </span>
                {r.onPlace && act("box", r.boxed ? `Back to its own pane: ${r.name}` : `Place on the chart: ${r.name}`, r.onPlace)}
                {act(r.hidden ? "eyeOff" : "eye", `${r.hidden ? "Show" : "Hide"} ${r.name}`, r.onHide)}
                {r.onSettings && act("gear", `${r.name} settings`, r.onSettings)}
                {r.onRemove && act("remove", `Remove ${r.name}`, r.onRemove)}
              </li>
            ))}
          </ul>
          <button type="button" className="uc-lg-head" onClick={onAdd}>+ Add a script or study</button>
        </div>
      )}
    </div>
  );
}

/** An order waiting for its price to be pressed. */
export interface Placing { side: Side; kind: "limit" | "stop" }
const KINDS: (Placing & { words: string; when: string })[] = [
  { side: "buy", kind: "limit", words: "▲ Buy limit", when: "Buy lower than now" },
  { side: "sell", kind: "limit", words: "▼ Sell limit", when: "Sell higher than now" },
  { side: "buy", kind: "stop", words: "▲ Buy stop", when: "Buy if it breaks up" },
  { side: "sell", kind: "stop", words: "▼ Sell stop", when: "Sell if it breaks down" },
];
/** Which order to place by pressing its price on the chart. */
export function OrderKinds({ why, tradeHref, onPick }: { readonly why: string | null; readonly tradeHref: string; readonly onPick: (order: Placing) => void }) {
  return (
    <>
      <p className="uc-hint-line">{why ?? "Pick one, then press its price on the chart. You can drag its lines before it is sent."}</p>
      <div className="uc-kinds">
        {KINDS.map((k) => (
          <button key={k.words} type="button" className="uc-kind" disabled={why !== null} onClick={() => onPick({ side: k.side, kind: k.kind })}>
            <strong>{k.words}</strong>
            <span>{k.when}</span>
          </button>
        ))}
      </div>
      <p className="uc-hint-line">Quicker still: drag Buy or Sell onto the chart and let go at your price.</p>
      <Link className="uc-chip" to={tradeHref}>Full ticket, with stop limit and expiry</Link>
    </>
  );
}

const SHOW_WORDS: Record<Shown, [string, string?]> = {
  switches: ["Account beside the market"],
  tools: ["Drawing tools down the side"],
  trades: ["My trades and orders"],
  alerts: ["My alerts"],
  drawings: ["My drawings"],
  quotes: ["Bid and ask lines"],
  grid: ["Grid"],
  countdown: ["Time left on the candle"],
  crosshair: ["Crosshair"],
  range: ["Where price is likely to end up", "Shaded behind the candles for the next 1, 4 and 24 hours the market is open. It can go further on the way."],
  warn_stuck: ["Warn when a market has stopped moving", "On the order ticket. It never holds an order back."],
  warn_shuts: ["Warn when a market shuts soon", "Where it has opened again further away than your stop before."],
  warn_roll: ["Warn when currency spreads often jump", "Around 17:00 New York, on the order ticket."],
  warn_size: ["Ask again before an unusually large order", "10 times your usual size or more, or more than your account can carry."],
  warn_tiny: ["Warn when a stop is very close"],
  warn_range: ["Warn when a stop is closer than price usually ends after 1 hour"],
};
/** The switches of the Layout sheet. */
export function ShowList({ rail, ranges = false, show, volume, onShow, onVolume, onReset }: {
  /** Whether this screen has room for the drawing tools beside the chart. */
  readonly rail: boolean;
  /** Whether the likely range may be shown at all. */
  readonly ranges?: boolean;
  readonly show: Record<Shown, boolean>;
  readonly volume: boolean;
  readonly onShow: (kind: Shown) => void;
  readonly onVolume: () => void;
  readonly onReset: () => void;
}) {
  const row = (label: string, hint: string | undefined, on: boolean, press: () => void) => (
    <label key={label} className="uc-show">
      <span>
        {label}
        {hint && <small>{hint}</small>}
      </span>
      <input type="checkbox" role="switch" checked={on} onChange={press} />
    </label>
  );
  return (
    <section aria-label="Show on the chart">
      <h3 className="uc-sheet-label">Show on the chart</h3>
      <div className="uc-shows">
        {(Object.keys(SHOW_WORDS) as Shown[]).filter((k) => (rail || k !== "tools") && (ranges || !NEEDS_RANGE.includes(k))).map((k) => row(SHOW_WORDS[k][0], SHOW_WORDS[k][1], show[k], () => onShow(k)))}
        {row("Volume", "On the chart, drag its name to move it. Press the name to change its size.", volume, onVolume)}
      </div>
      <button type="button" className="uc-chip" onClick={onReset}>Back to standard</button>
    </section>
  );
}

export interface ScriptInput {
  name: string;
  /** What it is called on screen, where that is not its name. */
  label?: string | undefined;
  kind: string;
  value: unknown;
  options?: string[] | undefined;
}
/** What the last run of a script said about it. */
export interface ScriptRun {
  inputs: ScriptInput[];
  problem?: string | undefined;
}

/** A script's own settings. Each is used as soon as it is a whole value. */
export function ScriptSettings({ inputs, values, onChange }: {
  readonly inputs: ScriptInput[];
  readonly values: Record<string, unknown>;
  readonly onChange: (values: Record<string, unknown>) => void;
}) {
  if (inputs.length === 0) return <p className="uc-hint-line">This script has nothing to set.</p>;
  const set = (name: string, value: unknown) => onChange({ ...values, [name]: value });
  return (
    <div className="uc-inputs">
      {inputs.map((i) => {
        const now = values[i.name] ?? i.value;
        if (i.kind === "bool")
          return (
            <label key={i.name} className="uc-show">
              <span>{i.label ?? i.name}</span>
              <input type="checkbox" role="switch" checked={Boolean(now)} onChange={(e) => set(i.name, e.target.checked)} />
            </label>
          );
        return (
          <label key={i.name} className="uc-input">
            <span>{i.label ?? i.name}</span>
            {i.options && i.options.length > 0 ? (
              <select value={String(now ?? "")} onChange={(e) => set(i.name, e.target.value)}>
                {i.options.map((o) => <option key={o} value={o}>{o}</option>)}
              </select>
            ) : (
              <Typed number={i.kind === "int" || i.kind === "float"} whole={i.kind === "int"} value={now} onValue={(v) => set(i.name, v)} />
            )}
          </label>
        );
      })}
      <p className="uc-hint-line">Changes show on the chart when you leave the box.</p>
    </div>
  );
}

function Typed({ number, whole, value, onValue }: { readonly number: boolean; readonly whole: boolean; readonly value: unknown; readonly onValue: (v: unknown) => void }) {
  const saved = String(value ?? "");
  const [text, setText] = useState(saved);
  useEffect(() => setText(saved), [saved]);
  const keep = () => {
    if (text === saved) return;
    if (!number) return onValue(text);
    const n = Number(text.trim().replace(",", "."));
    // What cannot be read goes back to what it was.
    if (text.trim() === "" || !Number.isFinite(n)) setText(saved);
    else onValue(whole ? Math.round(n) : n);
  };
  return <input inputMode={number ? "decimal" : "text"} value={text} onChange={(e) => setText(e.target.value)} onBlur={keep} onKeyDown={(e) => e.key === "Enter" && keep()} />;
}

/** One script that can be put on the chart. */
export interface FoundScript {
  id: string;
  name: string;
  about: string;
  on: boolean;
  /** "Add", "Install", "Start trial". */
  action: string;
}
export interface ScriptShelf {
  mine: FoundScript[];
  market: FoundScript[];
}

/** My scripts and the marketplace, in the sheet where studies are added. */
export function ScriptFinder({ query, find, onAdd, onRemove, onEdit, onDelete }: {
  readonly query: string;
  /** Changes when the lists may have. */
  readonly find: (query: string) => Promise<ScriptShelf>;
  readonly onAdd: (id: string) => Promise<void>;
  readonly onRemove: (id: string) => void;
  readonly onEdit?: ((id: string) => void) | undefined;
  readonly onDelete?: ((id: string) => void) | undefined;
}) {
  const [shelf, setShelf] = useState<ScriptShelf | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState("");
  const [asking, setAsking] = useState("");
  useEffect(() => {
    let alive = true;
    const t = window.setTimeout(() => {
      find(query.trim()).then(
        (s) => alive && (setShelf(s), setProblem("")),
        () => alive && setProblem("The marketplace could not be reached. Try again."),
      );
    }, query ? 250 : 0);
    return () => {
      alive = false;
      window.clearTimeout(t);
    };
  }, [find, query]);
  const add = async (s: FoundScript) => {
    setBusy(s.id);
    setProblem("");
    try {
      await onAdd(s.id);
    } catch (e) {
      setProblem(e instanceof Error && e.message ? `${s.name}: ${e.message}` : `${s.name} could not be added.`);
    } finally {
      setBusy("");
    }
  };
  const list = (title: string, rows: FoundScript[], mine: boolean): ReactNode =>
    rows.length > 0 && (
      <section aria-label={title}>
        <h3 className="uc-sheet-label">{title}</h3>
        <ul className="uc-finds">
          {rows.map((s) => (
            <li key={s.id}>
              <span>
                <strong>{s.name}</strong>
                <small>{s.about}</small>
              </span>
              {mine && onEdit && <button type="button" className="uc-chip" aria-label={`Edit ${s.name}`} onClick={() => onEdit(s.id)}>Edit</button>}
              {s.on ? (
                <button type="button" className="uc-chip" aria-label={`Remove ${s.name}`} onClick={() => onRemove(s.id)}>Remove</button>
              ) : (
                <button type="button" className="uc-chip uc-chip-primary" aria-label={`${s.action} ${s.name}`} disabled={busy !== ""} onClick={() => void add(s)}>
                  {busy === s.id ? "Adding…" : s.action}
                </button>
              )}
              {mine && !s.on && onDelete && (
                asking === s.id ? (
                  <button type="button" className="uc-chip is-danger" onClick={() => { setAsking(""); onDelete(s.id); }}>Delete for good</button>
                ) : (
                  <button type="button" className="uc-chip" aria-label={`Delete ${s.name}`} onClick={() => setAsking(s.id)}>Delete</button>
                )
              )}
            </li>
          ))}
        </ul>
      </section>
    );
  return (
    <>
      {problem && <p className="uc-hint-line" role="alert">{problem}</p>}
      {list("My scripts", shelf?.mine ?? [], true)}
      {list("From the marketplace", shelf?.market ?? [], false)}
    </>
  );
}
