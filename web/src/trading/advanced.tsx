import { useEffect, useState, type FormEvent } from "react";
import { friendlyError, Problem } from "../api/http";
import { useApp } from "../app/context";
import { Trading, jsonObjectDecoder, type Json } from "../api/trading";
import { monthGrid, spanDays, stepSpan, utcDay, type CalendarSpan } from "./calendar-range";
export type Document = { [key: string]: Json };
export function record(value: Json | undefined): Document {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? value
    : {};
}
export function list(value: Json | undefined): Document[] {
  return Array.isArray(value) ? value.map(record) : [];
}
export function text(value: Json | undefined) {
  return typeof value === "string" || typeof value === "number"
    ? String(value)
    : "";
}
export function number(value: Json | undefined) {
  return typeof value === "number" ? value : 0;
}
type Props = { api: Trading; ready: boolean; report: (e: unknown) => void };

export function RecommendedChannels({
  api,
  ready,
  report,
  onSaved,
}: Props & { onSaved: () => Promise<void> }) {
  const [channels, setChannels] = useState<Document[]>([]),
    [busy, setBusy] = useState(false);
  useEffect(() => {
    void api
      .recommendedChannels()
      .then((r) => setChannels(r.channels))
      .catch(report);
  }, [api, report]);
  async function apply(channel: Document) {
    setBusy(true);
    try {
      const live = await api.core("/settings", jsonObjectDecoder);
      const current = list(live.signal_channels),
        existing = current.find((c) => c.id === channel.id);
      const next = {
        ...existing,
        ...record(channel.setup),
        id: channel.id ?? 0,
        name: channel.name ?? "",
        mode: existing?.mode ?? "off",
      };
      await api.core("/settings", jsonObjectDecoder, "PUT", {
        ...live,
        signal_channels: existing
          ? current.map((c) => (c.id === channel.id ? next : c))
          : [...current, next],
      });
      await onSaved();
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <details>
      <summary>Brand channels and recommended setups</summary>
      {channels.map((c) => (
        <article className="trading-card" key={text(c.id)}>
          <b>{text(c.name)}</b>
          <p>
            Apply the brand's current take-profit, stops and layering setup.
            Your current channel mode is preserved; a new channel starts off.
          </p>
          <button disabled={!ready || busy} onClick={() => void apply(c)}>
            Use recommended setup
          </button>
        </article>
      ))}
    </details>
  );
}

export function LowAccountOverrides({ api, ready, report }: Props) {
  const [status, setStatus] = useState<Document | null>(null),
    [ack, setAck] = useState(false),
    [busy, setBusy] = useState(false);
  useEffect(() => {
    void api
      .core("/execution/low-account-override", jsonObjectDecoder)
      // Only an engine that runs strategies has these; anywhere else there is nothing to show.
      .then(setStatus, (e: unknown) => { if (!(e instanceof Problem)) report(e); });
  }, [api, report]);
  if (!status) return null;
  async function change(s: Document) {
    setBusy(true);
    try {
      setStatus(
        await api.core(
          "/execution/low-account-override",
          jsonObjectDecoder,
          "PUT",
          {
            account: status?.account ?? null,
            strategy_id: s.id,
            enabled: s.enabled !== true,
            expected_enabled: s.enabled === true,
            acknowledge: ack,
          },
        ),
      );
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section>
      <h2>Small account strategies</h2>
      <p>
        Equity {text(status.equity)} {text(record(status.account).currency)}.
        Enabling an override accepts the strategy's increased small-account
        risk.
      </p>
      <label>
        <input
          type="checkbox"
          checked={ack}
          onChange={(e) => setAck(e.target.checked)}
        />{" "}
        I acknowledge the small-account risk.
      </label>
      {list(status.strategies).map((s) => (
        <article className="trading-card" key={text(s.id)}>
          <b>{text(s.name)}</b>
          <p>
            {s.eligible ? "Eligible" : "Outside eligibility"} · Threshold{" "}
            {text(s.threshold_cash)} {text(s.currency)} · Override{" "}
            {s.enabled ? "enabled" : "disabled"}
          </p>
          <button
            disabled={!ready || busy || (s.enabled !== true && !ack)}
            onClick={() => void change(s)}
          >
            {s.enabled ? "Disable" : "Enable"} override
          </button>
        </article>
      ))}
    </section>
  );
}

const SPANS: CalendarSpan[] = ["Day", "Week", "Month"];
const dayTitle = (t: number, opts: Intl.DateTimeFormatOptions) =>
  new Date(t).toLocaleDateString("en-GB", { timeZone: "UTC", ...opts });

/** The week's economic releases, from the calendar the hub keeps: it needs no account. */
export function TradingCalendar() {
  const { hub } = useApp();
  const [calendar, setCalendar] = useState<Document | null>(null);
  const [failed, setFailed] = useState("");
  const [span, setSpan] = useState<CalendarSpan>("Week");
  const [anchor, setAnchor] = useState(() => utcDay(Date.now()));
  useEffect(() => {
    const load = () =>
      void hub.call("/v1/market/calendar", jsonObjectDecoder).then(
        (c) => { setCalendar(c); setFailed(""); },
        (e: unknown) => setFailed(friendlyError(e)),
      );
    load();
    const id = setInterval(load, 60_000);
    return () => clearInterval(id);
  }, [hub]);
  if (!calendar)
    return failed ? <p role="alert">The calendar did not load: {failed}</p> : <p role="status">Loading the calendar…</p>;
  const actuals = calendar.has_actuals !== false;
  const byDay = new Map<number, Document[]>();
  for (const e of list(calendar.events).sort((x, y) => number(x.timestamp) - number(y.timestamp))) {
    const d = utcDay(number(e.timestamp) * 1000);
    byDay.set(d, [...(byDay.get(d) ?? []), e]);
  }
  const today = utcDay(Date.now());
  const days = spanDays(span, anchor);
  const title =
    span === "Day"
      ? dayTitle(anchor, { weekday: "long", day: "numeric", month: "long" })
      : span === "Week"
        ? `${dayTitle(days[0] ?? anchor, { day: "numeric", month: "short" })} – ${dayTitle(days[6] ?? anchor, { day: "numeric", month: "short" })}`
        : dayTitle(anchor, { month: "long", year: "numeric" });
  const mark = (imp: Json | undefined) => (text(imp) === "high" ? "◆" : text(imp) === "medium" ? "▲" : "●");
  return (
    <section>
      <h2>Economic calendar</h2>
      {text(calendar.note) && <p>{text(calendar.note)}</p>}
      <div role="group" className="calendar-spans" aria-label="Calendar span">
        {SPANS.map((s) => (
          <button key={s} aria-pressed={span === s} onClick={() => setSpan(s)}>
            {s}
          </button>
        ))}
      </div>
      <div>
        <button onClick={() => setAnchor(stepSpan(span, anchor, -1))}>‹ Back</button>{" "}
        <b>{title}</b> <button onClick={() => setAnchor(stepSpan(span, anchor, 1))}>Next ›</button>
        {anchor !== today && <button onClick={() => setAnchor(today)}>Back to today</button>}
      </div>
      {!actuals && list(calendar.events).length > 0 && (
        <p>This feed gives forecast and previous only; it does not publish the actual figures.</p>
      )}
      {span === "Month" ? (
        <table className="calendar-month">
          <thead>
            <tr>
              {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((d) => (
                <th key={d}>{d}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {monthGrid(anchor).map((row, i) => (
              <tr key={i}>
                {row.map((d, j) => {
                  if (d === null) return <td key={j} />;
                  const evs = byDay.get(d) ?? [];
                  const n = (imp: string) => evs.filter((e) => text(e.importance) === imp).length;
                  return (
                    <td key={j} aria-current={d === today ? "date" : undefined}>
                      <button
                        onClick={() => {
                          setAnchor(d);
                          setSpan("Day");
                        }}
                      >
                        {new Date(d).getUTCDate()}
                        {n("high") > 0 && <span> ◆{n("high")}</span>}
                        {n("medium") > 0 && <span> ▲{n("medium")}</span>}
                      </button>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        days.map((d) => (
          <div key={d}>
            <h3>
              {dayTitle(d, { weekday: "long", day: "numeric", month: "long" })}
              {d === today ? " · today" : ""}
            </h3>
            {(byDay.get(d) ?? []).length === 0 && <p>{calendar.ok === false ? "The news could not be loaded, so this day may have releases." : "No releases in the calendar for this day."}</p>}
            {(byDay.get(d) ?? []).map((e, i) => (
              <article className="trading-card" key={i}>
                <b>
                  {mark(e.importance)} {text(e.currency)} {text(e.name)}
                </b>
                <p>
                  {new Date(number(e.timestamp) * 1000).toLocaleTimeString("en-GB", { timeZone: "UTC", hour: "2-digit", minute: "2-digit" })} UTC
                </p>
                <p>
                  Forecast {text(e.forecast) || "—"} · Previous {text(e.previous) || "—"}
                  {actuals && <> · Actual {text(e.actual) || "—"}</>}
                </p>
              </article>
            ))}
          </div>
        ))
      )}
    </section>
  );
}

export function ChannelRulesEditor({
  api,
  channel,
  ready,
  report,
  onSaved,
}: {
  api: Trading;
  channel: Document;
  ready: boolean;
  report: (e: unknown) => void;
  onSaved: () => Promise<void>;
}) {
  const [draft, setDraft] = useState(channel),
    [busy, setBusy] = useState(false),
    [note, setNote] = useState("");
  function update(key: string, value: Json) {
    setDraft((s) => ({ ...s, [key]: value }));
  }
  async function save(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const plan = list(draft.take_profit_plan);
      if (plan.reduce((sum, p) => sum + number(p.close_pct), 0) > 100)
        throw new Error("Target steps must close 100% or less in total.");
      const live = await api.core("/settings", jsonObjectDecoder);
      const editedKeys = [
        "take_profit_plan",
        "zone_entry",
        "range_layers",
        "max_layers",
        "ladder_layers",
        "layer_gap_pips",
        "entry_offset_pips",
        "layer_weights",
        "accept_relayers",
      ];
      const patch = Object.fromEntries(
        editedKeys
          .filter((k) => draft[k] !== undefined)
          .map((k) => [k, draft[k]]),
      );
      await api.core("/settings", jsonObjectDecoder, "PUT", {
        ...live,
        signal_channels: list(live.signal_channels).map((c) =>
          c.id === channel.id
            ? {
                ...c,
                ...patch,
                exit: {
                  ...record(c.exit),
                  broker_target: record(draft.exit).broker_target,
                },
              }
            : c,
        ),
      });
      setNote("Channel rules saved.");
      await onSaved();
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  const plan = list(draft.take_profit_plan);
  return (
    <form onSubmit={save} className="trading-card">
      <h3>{text(channel.name)} trading rules</h3>
      <div className="trading-grid">
        <label>
          Zone entry
          <select
            value={text(draft.zone_entry) || "middle"}
            onChange={(e) => update("zone_entry", e.target.value)}
          >
            {["near_edge", "middle", "far_edge"].map((v) => (
              <option key={v}>{v}</option>
            ))}
          </select>
        </label>
        {[
          ["range_layers", "Zone layers"],
          ["max_layers", "Maximum layers"],
          ["ladder_layers", "Ladder layers"],
          ["layer_gap_pips", "Layer spacing (pips)"],
          ["entry_offset_pips", "Entry offset (pips)"],
        ].map(
          ([k, label]) =>
            k && (
              <label key={k}>
                {label}
                <input
                  type="number"
                  min="0"
                  step="any"
                  value={number(draft[k])}
                  onChange={(e) => update(k, Number(e.target.value))}
                />
              </label>
            ),
        )}
        <label>
          Broker target number
          <input
            type="number"
            min="0"
            step="1"
            value={number(record(draft.exit).broker_target)}
            onChange={(e) =>
              update("exit", {
                ...record(draft.exit),
                broker_target: Number(e.target.value),
              })
            }
          />
        </label>
        <label>
          Layer weights (comma separated)
          <input
            value={
              Array.isArray(draft.layer_weights)
                ? draft.layer_weights.join(", ")
                : ""
            }
            onChange={(e) =>
              update(
                "layer_weights",
                e.target.value
                  .split(",")
                  .filter((x) => x.trim())
                  .map(Number),
              )
            }
          />
        </label>
      </div>
      <label>
        <input
          type="checkbox"
          checked={draft.accept_relayers !== false}
          onChange={(e) => update("accept_relayers", e.target.checked)}
        />{" "}
        Accept relayers
      </label>
      <h4>Target steps</h4>
      {plan.map((p, i) => (
        <div key={i} className="trading-grid">
          <label>
            Target
            <input
              type="number"
              min="1"
              value={number(p.target)}
              onChange={(e) =>
                update(
                  "take_profit_plan",
                  plan.map((v, j) =>
                    j === i ? { ...v, target: Number(e.target.value) } : v,
                  ),
                )
              }
            />
          </label>
          <label>
            Close percent
            <input
              type="number"
              min="0"
              max="100"
              value={number(p.close_pct)}
              onChange={(e) =>
                update(
                  "take_profit_plan",
                  plan.map((v, j) =>
                    j === i ? { ...v, close_pct: Number(e.target.value) } : v,
                  ),
                )
              }
            />
          </label>
          <label>
            Stop after
            <select
              value={text(p.stop_after)}
              onChange={(e) =>
                update(
                  "take_profit_plan",
                  plan.map((v, j) =>
                    j === i ? { ...v, stop_after: e.target.value } : v,
                  ),
                )
              }
            >
              {["keep", "breakeven", "previous_target"].map((v) => (
                <option key={v}>{v}</option>
              ))}
            </select>
          </label>
          <button
            type="button"
            onClick={() =>
              update(
                "take_profit_plan",
                plan.filter((_, j) => j !== i),
              )
            }
          >
            Remove step
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() =>
          update("take_profit_plan", [
            ...plan,
            { target: plan.length + 1, close_pct: 0, stop_after: "keep" },
          ])
        }
      >
        Add target step
      </button>{" "}
      <button disabled={!ready || busy}>Save channel rules</button>
      {note && <p role="status">{note}</p>}
    </form>
  );
}

export { StrategyEditor } from "./strategy-stepper";
