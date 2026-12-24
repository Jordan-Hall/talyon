// Rules: the member's non-negotiables for the account in use. The engine checks
// every order against them. A rule is free to change for its first day; after
// that a change waits 24 hours and can be called off.
import { useCallback, useEffect, useState, type ReactNode } from "react";

import { array, nullable, num, object, str, withDefault } from "../api/decode";
import { friendlyError } from "../api/http";
import { jsonObjectDecoder } from "../api/trading";
import { ConnectCard } from "../components/ConnectCard";
import { useDesk, useDeskLive } from "../trading/desk";
import { useDayResult } from "../trading/day-result";
import {
  DAYS, DOES, KINDS, PACKS, above, canAddStep, doesAfter, doesFor, draft, draftFrom, kindOf, nextStep, problemWith, ruleFrom, triggersAfter, withKind, words,
  type Does, type Draft, type Pack, type RuleJson, type Step, type Trigger, type Zone,
} from "../trading/rule-draft";
import { sameRule } from "../trading/rule-draft";
import { Sheet } from "../ui/Sheet";
import { ErrorNote, Loading, Page, useSubmit } from "../ui/ui";

const bookDecoder = object({
  rules: array(object({
    rule: jsonObjectDecoder, text: str, free_until_ms: num, links: withDefault(array(str), []),
    progress: withDefault(nullable(object({ fired: num, resets_ms: num })), null),
  })),
  pending: array(object({ id: str, effective_ms: num, to: nullable(jsonObjectDecoder), text: withDefault(nullable(str), null) })),
  now_ms: num,
});
type Book = ReturnType<typeof bookDecoder>;
type Line = Book["rules"][number];
const readingDecoder = object({ rules: array(object({ sentence: str, rule: jsonObjectDecoder, text: str })), unread: array(str) });
type Reading = ReturnType<typeof readingDecoder>;

const left = (ms: number) => { const m = Math.max(1, Math.ceil(ms / 60_000)); return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`; };
const idOf = (l: Line) => String(l.rule.id ?? "");

type Open = { at: "add" } | { at: "read"; reading: Reading } | { at: "form"; draft: Draft; said?: string } | { at: "pack"; pack: Pack } | { at: "remove"; line: Line } | null;

/** What a rule does, step by step, before it is saved. */
const Preview = ({ d }: { d: Draft }) => <ol className="rule-links">{words(d).map((w, i) => <li key={i}>{w}</li>)}</ol>;

function StepRow({ d, i, onChange, onRemove }: { d: Draft; i: number; onChange: (s: Step) => void; onRemove: () => void }) {
  const s = d.steps[i]!, before = above(d, i);
  const names: Record<Trigger, string> = { losses: "More losses", down: "The day is down by", at_once: "Straight after" };
  return (
    <fieldset className="rule-step">
      <legend>Step {i + 2}</legend>
      <label>If this happens next
        <select value={s.on} onChange={(e) => { const on = e.target.value as Trigger, can = doesAfter(before, on); onChange({ ...s, on, value: on === "at_once" ? "" : s.value || "1", does: can.includes(s.does) ? s.does : can[0]! }); }}>
          {triggersAfter(before).map((t) => <option key={t} value={t}>{names[t]}</option>)}
        </select>
      </label>
      {s.on !== "at_once" && <label>{s.on === "losses" ? "How many more" : "Percent"}<input inputMode="decimal" value={s.value} onChange={(e) => onChange({ ...s, value: e.target.value })} /></label>}
      <label>Do this
        <select value={s.does} onChange={(e) => onChange({ ...s, does: e.target.value as Does })}>
          {doesAfter(before, s.on).map((a) => <option key={a} value={a}>{DOES[a]}</option>)}
        </select>
      </label>
      {s.does === "pause_minutes" && <label>For how many minutes<input inputMode="numeric" value={s.minutes} onChange={(e) => onChange({ ...s, minutes: e.target.value })} /></label>}
      <button type="button" onClick={onRemove}>Remove this step</button>
    </fieldset>
  );
}

const HOURS: [string, Partial<Draft>][] = [
  ["Weekdays", { days: [1, 2, 3, 4, 5] }],
  ["London 08:00 to 13:00", { from: "08:00", to: "13:00", zone: "london" }],
  ["Overlap 13:00 to 17:00", { from: "13:00", to: "17:00", zone: "london" }],
  ["London and New York 08:00 to 17:00", { from: "08:00", to: "17:00", zone: "london" }],
  ["Clear", { days: [], from: "", to: "" }],
];

function RuleForm({ start, said, onSave, busy, error }: { start: Draft; said?: string | undefined; onSave: (rule: RuleJson) => void; busy: boolean; error: string | null }) {
  const [d, setD] = useState(start);
  const set = (next: Partial<Draft>) => setD((now) => ({ ...now, ...next }));
  const kind = kindOf(d.kind), problem = problemWith(d), can = doesFor(d.kind);
  return (
    <form className="rule-form" onSubmit={(e) => { e.preventDefault(); if (!problem) onSave(ruleFrom(d)); }}>
      {said && <p className="muted">You said: “{said}”</p>}
      <section className="rule-preview" aria-label="Your rule in plain English" aria-live="polite"><Preview d={d} /></section>
      <label>What to watch
        <select data-first value={d.kind} onChange={(e) => setD(withKind(d, e.target.value))}>
          {[...new Set(KINDS.map((k) => k.group))].map((g) => (
            <optgroup key={g} label={g}>{KINDS.filter((k) => k.group === g).map((k) => <option key={k.key} value={k.key}>{k.label}</option>)}</optgroup>
          ))}
        </select>
      </label>
      {kind.unit && (
        <>
          <label>{kind.unit.charAt(0).toUpperCase() + kind.unit.slice(1)}<input inputMode="decimal" value={d.value} onChange={(e) => set({ value: e.target.value })} /></label>
          <div className="quick" role="group" aria-label="Common values">
            {kind.quick?.map((q) => <button key={q} type="button" aria-pressed={d.value === String(q)} onClick={() => set({ value: String(q) })}>{q}</button>)}
          </div>
        </>
      )}
      {can.length > 1 && (
        <label>What happens
          <select value={d.does} onChange={(e) => set({ does: e.target.value as Does, steps: [] })}>{can.map((a) => <option key={a} value={a}>{DOES[a]}</option>)}</select>
        </label>
      )}
      {d.does === "pause_minutes" && <label>Pause for how many minutes<input inputMode="numeric" value={d.minutes} onChange={(e) => set({ minutes: e.target.value })} /></label>}
      {kind.chain && (
        <>
          <h3>And if it keeps going</h3>
          {d.steps.map((_, i) => (
            <StepRow key={i} d={d} i={i} onChange={(s) => set({ steps: d.steps.map((x, j) => (j === i ? s : x)) })} onRemove={() => set({ steps: d.steps.slice(0, i) })} />
          ))}
          {canAddStep(d) ? <button type="button" onClick={() => set({ steps: [...d.steps, nextStep(d)] })}>Add a step</button> : d.steps.length === 0 && <p className="muted small">Nothing can follow this.</p>}
        </>
      )}
      <label>Whose trades
        <select value={d.who} onChange={(e) => set({ who: e.target.value as Draft["who"] })}>
          <option value="all">All trades</option><option value="own">Only ones placed by hand</option><option value="auto">Only automatic ones</option>
        </select>
      </label>
      <details open={d.kind === "outside_hours" || d.kind === "holding_overnight" || d.days.length > 0 || !!d.from || !!d.markets || undefined}>
        <summary>Markets, days and hours</summary>
        <label>Markets, separated by commas. Blank is all of them<input value={d.markets} placeholder="XAUUSD, BTCUSD" autoCapitalize="characters" onChange={(e) => set({ markets: e.target.value })} /></label>
        <div className="quick" role="group" aria-label="Common days and hours">{HOURS.map(([name, h]) => <button key={name} type="button" onClick={() => set(h)}>{name}</button>)}</div>
        <div className="quick" role="group" aria-label="Days">
          {DAYS.map((name, i) => <button key={name} type="button" aria-pressed={d.days.includes(i + 1)} onClick={() => set({ days: d.days.includes(i + 1) ? d.days.filter((x) => x !== i + 1) : [...d.days, i + 1] })}>{name}</button>)}
        </div>
        <div className="sheet-pair is-three">
          <label>From<input type="time" value={d.from} onChange={(e) => set({ from: e.target.value })} /></label>
          <label>To<input type="time" value={d.to} onChange={(e) => set({ to: e.target.value })} /></label>
          <label>Time zone<select value={d.zone} onChange={(e) => set({ zone: e.target.value as Zone })}><option value="london">London</option><option value="new_york">New York</option><option value="fixed">UTC</option></select></label>
        </div>
      </details>
      {problem && <p className="muted small" role="status">▲ {problem}</p>}
      <ErrorNote message={error} />
      <div className="sheet-actions"><button className="primary" disabled={busy || problem !== null}>{busy ? "Saving…" : d.base ? "Save the change" : "Add the rule"}</button></div>
    </form>
  );
}

function ReadBack({ reading, onAdd, onBuild, busy, error }: { reading: Reading; onAdd: (rules: RuleJson[]) => void; onBuild: (said: string) => void; busy: boolean; error: string | null }) {
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  const chosen = reading.rules.filter((_, i) => !off.has(i));
  return (
    <>
      <ul className="sheet-list">
        {reading.rules.map((r, i) => (
          <li key={i}><label className="switch-row"><span><strong>{r.text}</strong><span className="muted small">You said: “{r.sentence}”</span></span>
            <input type="checkbox" role="switch" checked={!off.has(i)} onChange={() => setOff((s) => { const n = new Set(s); if (!n.delete(i)) n.add(i); return n; })} /></label></li>
        ))}
      </ul>
      {reading.unread.length > 0 && <h3>Not read as a rule</h3>}
      {reading.unread.map((s, i) => <div key={i} className="sheet-split"><span>“{s}”</span><button type="button" onClick={() => onBuild(s)}>Set it up</button></div>)}
      <ErrorNote message={error} />
      <div className="sheet-actions"><button type="button" className="primary" disabled={busy || chosen.length === 0} onClick={() => onAdd(chosen.map((r) => r.rule))}>{busy ? "Adding…" : `Add ${chosen.length} rule${chosen.length === 1 ? "" : "s"}`}</button></div>
    </>
  );
}

const Packs = ({ onPick }: { onPick: (p: Pack) => void }) => (
  <ul className="sheet-list">
    {PACKS.map((p) => <li key={p.name}><button type="button" className="sheet-row" onClick={() => onPick(p)}><span><strong>{p.name}</strong><span className="muted small">{p.about}</span></span><span className="chevron" aria-hidden="true">›</span></button></li>)}
  </ul>
);

/** How much of the day's loss limit is used, when a rule sets one. */
function LossMeter({ book }: { book: Book }) {
  const day = useDayResult();
  const limits = book.rules.flatMap(({ rule }) => { const l = (rule.limit ?? {}) as RuleJson; return l.metric === "day_pnl_pct" && typeof l.value === "number" && l.value < 0 ? [-l.value] : []; });
  if (!limits.length) return null;
  const most = Math.min(...limits), lost = day?.pct == null ? null : Math.max(0, -day.pct);
  return (
    <section className="card loss-meter">
      <div className="sheet-split"><span>Lost today</span><strong>{lost === null ? "Reading…" : `${lost.toFixed(1)}% of ${most}%`}</strong></div>
      <meter min={0} max={most} value={lost ?? 0} aria-label="Lost today against your limit" />
    </section>
  );
}

function RuleCard({ line, waiting, now, onEdit, onRemove, onKeep, busy }: { line: Line; waiting: Book["pending"][number] | undefined; now: number; onEdit: (() => void) | null; onRemove: () => void; onKeep: () => void; busy: boolean }) {
  const links = line.links.length > 1 ? line.links : null;
  return (
    <li className="card rule-card">
      {links ? <ol className="rule-links">{links.map((l, i) => <li key={i}>{line.progress && i < line.progress.fired ? "✓ " : ""}{l}</li>)}</ol> : <h3>{line.text}</h3>}
      {line.progress && links && <p className="muted small">{line.progress.fired === 0 ? "No step reached today." : `Step ${Math.min(line.progress.fired, links.length)} of ${links.length} reached today.`} Starts over at midnight UTC.</p>}
      {waiting ? (
        <>
          <p><strong>◷ {waiting.to === null ? "Comes off" : "Changes"} in {left(waiting.effective_ms - now)}</strong>{waiting.text && ` to: ${waiting.text}`}</p>
          <button type="button" disabled={busy} onClick={onKeep}>Keep it as it is</button>
        </>
      ) : (
        <>
          <p className="muted small">{now < line.free_until_ms ? `Free to change for ${left(line.free_until_ms - now)} more` : "Changes take 24 hours"}</p>
          <div className="row-actions">
            {onEdit ? <button type="button" onClick={onEdit}>Edit</button> : <span className="muted small">Edit this one in the app.</span>}
            <button type="button" onClick={onRemove}>Remove…</button>
          </div>
        </>
      )}
    </li>
  );
}

function NonNegotiables() {
  const { trading, desk } = useDesk();
  const [book, setBook] = useState<Book | null>(null);
  const [failed, setFailed] = useState("");
  const [open, setOpen] = useState<Open>(null);
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const load = useCallback(() => trading.core("/rulebook", bookDecoder).then((b) => { setBook(b); setFailed(""); }, (e: unknown) => setFailed(friendlyError(e))), [trading]);
  useEffect(() => {
    setBook(null);
    void load();
    const timer = setInterval(() => void load(), 60_000);
    return () => clearInterval(timer);
  }, [load]);
  useEffect(() => desk.listen((name) => { if (name === "rulebook") void load(); }), [desk, load]);

  const [job, setJob] = useState<(() => Promise<void>) | null>(null);
  const { busy, error, submit, setError } = useSubmit(async () => { await job?.(); });
  // The job is set first, then run, so one busy flag and one error serve every button.
  useEffect(() => { if (job) { submit(); setJob(null); } }, [job]);
  const run = (work: () => Promise<void>) => setJob(() => work);
  const show = (next: Open) => { setError(null); setOpen(next); };
  const add = (wanted: RuleJson[]) => run(async () => {
    const rules = wanted.filter((r) => !book?.rules.some((l) => sameRule(l.rule, r)));
    if (!rules.length) { setNote(wanted.length === 1 ? "You already have that rule." : "You already have those rules."); setText(""); setOpen(null); return; }
    let done = 0;
    try {
      for (const rule of rules) { setBook(await trading.core("/rulebook/rules", bookDecoder, "POST", rule)); done++; }
    } catch (e) {
      if (done === 0) throw e;
      setNote(`${done} of ${rules.length} were added. The next one was not: ${friendlyError(e)}`);
      setOpen(null);
      return;
    }
    setNote(`${done} rule${done === 1 ? "" : "s"} added. Every order is checked against ${done === 1 ? "it" : "them"} from now on.`);
    setText("");
    setOpen(null);
  });
  const save = (from: Draft) => (rule: RuleJson) => {
    if (!from.base) return add([rule]);
    const id = encodeURIComponent(String(from.base.id));
    run(async () => {
      const next = await trading.core(`/rulebook/rules/${id}`, bookDecoder, "PUT", rule);
      setBook(next);
      setNote(next.pending.some((p) => p.id === from.base?.id) ? "The change comes in after 24 hours. The old rule stands until then." : "Rule changed.");
      setOpen(null);
    });
  };

  if (!book) return failed ? <><ErrorNote message={`Your rules did not load: ${failed}`} /><button type="button" onClick={() => void load()}>Try again</button></> : <Loading what="your rules" />;
  const sheet = (title: string, children: ReactNode, back?: Open) => <Sheet title={title} onClose={() => show(null)} onBack={back ? () => show(back) : undefined}>{children}</Sheet>;
  return (
    <div className="rules-layout">
      <div className="rules-main">
        <div className="sheet-split">
          <p>Promises you make to yourself. Every order is checked against them, by hand or automatic. None are set for you.</p>
          <button type="button" className="primary" onClick={() => show({ at: "add" })}>Add rules</button>
        </div>
        {note && <p role="status" className="notice">{note}</p>}
        {failed && <ErrorNote message={`Not up to date: ${failed}`} />}
        {!open && <ErrorNote message={error} />}
        <LossMeter book={book} />
        {book.rules.length === 0 ? (
          <section className="card"><h2>None set yet</h2><p className="muted">Start with a pack, or say your rules in your own words.</p></section>
        ) : (
          <ul className="rule-cards">
            {book.rules.map((l) => {
              const d = draftFrom(l.rule);
              return (
                <RuleCard key={idOf(l)} line={l} now={book.now_ms} busy={busy} waiting={book.pending.find((p) => p.id === idOf(l))}
                  onEdit={d && (() => show({ at: "form", draft: d }))} onRemove={() => show({ at: "remove", line: l })}
                  onKeep={() => run(async () => { setBook(await trading.core(`/rulebook/pending/${encodeURIComponent(idOf(l))}`, bookDecoder, "DELETE")); setNote("The rule stays as it is."); })} />
              );
            })}
          </ul>
        )}
      </div>
      <section className="card" aria-labelledby="packs-title"><h2 id="packs-title">Quick packs</h2><Packs onPick={(pack) => show({ at: "pack", pack })} /></section>
      {open?.at === "add" && sheet("Add non-negotiables", (
        <>
          <label>In your own words
            <textarea data-first maxLength={2000} rows={5} value={text} onChange={(e) => setText(e.target.value)} placeholder="Never risk more than 1%. Stop after 3 losses in a row. No trades near big news." />
          </label>
          <ErrorNote message={error} />
          <button type="button" className="primary" disabled={busy || !text.trim()} onClick={() => run(async () => show({ at: "read", reading: await trading.core("/rulebook/read", readingDecoder, "POST", { text }) }))}>{busy ? "Reading…" : "Read my rules"}</button>
          <button type="button" onClick={() => show({ at: "form", draft: draft("risk_pct", { value: "1" }) })}>Build one step by step</button>
          <h3>Or add a pack</h3>
          <Packs onPick={(pack) => show({ at: "pack", pack })} />
        </>
      ))}
      {open?.at === "read" && sheet("Is this what you meant?", <ReadBack reading={open.reading} busy={busy} error={error} onAdd={add} onBuild={(said) => show({ at: "form", draft: draft("risk_pct"), said })} />, { at: "add" })}
      {open?.at === "form" && sheet(open.draft.base ? "Edit rule" : "Add a rule", <RuleForm start={open.draft} said={open.said} busy={busy} error={error} onSave={save(open.draft)} />, open.draft.base ? undefined : { at: "add" })}
      {open?.at === "pack" && sheet(open.pack.name, (
        <>
          <p>{open.pack.about}</p>
          {open.pack.rules.map((d) => <section key={d.kind} className="rule-preview"><Preview d={d} /></section>)}
          <ErrorNote message={error} />
          <div className="sheet-actions"><button type="button" onClick={() => show(null)}>Not now</button><button type="button" className="primary" disabled={busy} onClick={() => add(open.pack.rules.map(ruleFrom))}>{busy ? "Adding…" : `Add ${open.pack.rules.length} rule${open.pack.rules.length === 1 ? "" : "s"}`}</button></div>
        </>
      ))}
      {open?.at === "remove" && sheet("Remove this rule?", (
        <>
          <p><strong>{open.line.text}</strong></p>
          <p>{Date.now() < open.line.free_until_ms ? "It is less than a day old, so it comes off now." : "It comes off in 24 hours. You can change your mind until then."}</p>
          <ErrorNote message={error} />
          <div className="sheet-actions">
            <button type="button" data-first onClick={() => show(null)}>Keep it</button>
            <button type="button" className="danger" disabled={busy} onClick={() => run(async () => {
              const next = await trading.core(`/rulebook/rules/${encodeURIComponent(idOf(open.line))}`, bookDecoder, "DELETE");
              setBook(next);
              setNote(next.pending.some((p) => p.id === idOf(open.line)) ? "The rule comes off in 24 hours." : "Rule removed.");
              setOpen(null);
            })}>{busy ? "Removing…" : "Remove"}</button>
          </div>
        </>
      ))}
    </div>
  );
}

export function RulesPage() {
  const { account, link } = useDesk();
  const { state } = useDeskLive();
  return (
    <Page title="Rules">
      {!account ? <ConnectCard words="Your non-negotiables are kept with each account." />
        : link.state !== "on" && !state ? <Loading what="your rules" />
        : <NonNegotiables key={account.id} />}
    </Page>
  );
}
