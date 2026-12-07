// The member's trade journal: a dashboard of their closed trades, the trades
// themselves, their mindset and notes, one entry to write up, a trade logged
// by hand, starting balances and sharing. Private to the member; trades from
// the app arrive by themselves (the phone syncs them), and none of it is
// sample data.

import { useCallback, useEffect, useMemo, useState, type ChangeEvent, type FormEvent, type ReactNode } from "react";

import {
  RESULTS,
  type JournalAccount,
  type JournalEntry,
  type JournalFilter,
  type JournalSummary,
  type NewEntry,
  type PageMark,
  type Person,
  type Tally,
} from "../api/community";
import { friendlyError } from "../api/http";
import type { Account } from "../api/types";
import { useApp } from "../app/context";
import { Link, navigate } from "../app/router";
import {
  entryPatch,
  equityPath,
  formFor,
  imageProblem,
  mindsetWords,
  plain,
  resultWords,
  rWords,
  sideWords,
  sourceWords,
  splitList,
  typedNumber,
  winRateWords,
  type EntryForm,
} from "../community/words";
import { moneyTone, moneyWords, StatTile } from "../ui/sections";
import { ErrorNote, Field, Loading, Notice, Page, useLoad } from "../ui/ui";
import { day, Gated, SignedImage, when } from "./community";
import { TradeReviewPanel, type ReviewBarLoader } from "../trading/TradeReview";
import { reviewFromJournal } from "../trading/trade-replay";
import { formatMoney } from "../trading/format";

/** Decimals the entry's own prices were written with, 2 to 5. */
function priceDigits(prices: readonly (number | null)[]): number {
  let digits = 2;
  for (const p of prices) {
    if (p === null) continue;
    const decimals = (String(p).split(".")[1] ?? "").length;
    digits = Math.max(digits, Math.min(decimals, 5));
  }
  return digits;
}

// ---- small pieces -------------------------------------------------------------------

function Money({ value, currency = "" }: { value: number | null; currency?: string }) {
  if (value === null) return <span>—</span>;
  const tone = moneyTone(value);
  return <span className={tone ? `tone-${tone}` : undefined}>{moneyWords(value, currency)}</span>;
}

function currencyOf(s: JournalSummary): string {
  return s.currencies.length === 1 ? (s.currencies[0] ?? "") : "";
}

/** The summary's figures, as the Dashboard and a shared journal show them. */
export function SummaryTiles({ summary }: { summary: JournalSummary }) {
  const ccy = currencyOf(summary);
  return (
    <dl className="snapshot tiles">
      <StatTile label="Net" value={moneyWords(summary.net, ccy)} tone={moneyTone(summary.net)} caption={`${summary.trades} closed ${summary.trades === 1 ? "trade" : "trades"}`} />
      <StatTile label="Win rate" value={winRateWords(summary.win_rate)} caption={`${summary.wins} won · ${summary.losses} lost · ${summary.breakeven} breakeven`} />
      <StatTile label="Profit factor" value={plain(summary.profit_factor)} caption="won over lost" />
      <StatTile label="Average win" value={summary.average_win === null ? "—" : moneyWords(summary.average_win, ccy)} tone={summary.average_win === null ? undefined : moneyTone(summary.average_win)} />
      <StatTile label="Average loss" value={summary.average_loss === null ? "—" : moneyWords(summary.average_loss, ccy)} tone={summary.average_loss === null ? undefined : moneyTone(summary.average_loss)} />
      <StatTile label="Average R" value={rWords(summary.average_r)} caption={summary.r_trades ? `over ${summary.r_trades} trades with a stop` : "needs trades with a stop"} />
      <StatTile label="Best" value={summary.best === null ? "—" : moneyWords(summary.best, ccy)} tone={summary.best === null ? undefined : moneyTone(summary.best)} />
      <StatTile label="Worst" value={summary.worst === null ? "—" : moneyWords(summary.worst, ccy)} tone={summary.worst === null ? undefined : moneyTone(summary.worst)} />
      <StatTile label="Balance" value={summary.balance === null ? "—" : formatMoney(summary.balance, ccy)} caption={summary.starting_balance === null ? "set a starting balance" : `from ${formatMoney(summary.starting_balance, ccy)}`} />
    </dl>
  );
}

/** The balance after each closed trade, from the starting balance. A neutral line: colour is for actions and direction. */
export function EquityCurve({ summary }: { summary: JournalSummary }) {
  const w = 600;
  const h = 160;
  const path = equityPath(summary.equity, summary.starting_balance, w, h);
  if (!path) return <p className="muted small">The curve draws once there are closed trades to plot.</p>;
  const first = summary.starting_balance ?? summary.equity[0]?.balance ?? 0;
  const last = summary.equity[summary.equity.length - 1]?.balance ?? first;
  return (
    <figure className="equity">
      <svg viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" role="img" aria-label={`Balance from ${plain(first)} to ${plain(last)} over ${summary.equity.length} closed trades`}>
        <path d={path.d} fill="none" stroke="currentColor" strokeWidth="2" vectorEffect="non-scaling-stroke" />
      </svg>
      <figcaption className="muted small">
        {summary.starting_balance === null ? "From the first closed trade" : `From the starting balance ${plain(summary.starting_balance)}`} · low {plain(path.min)} · high {plain(path.max)}
      </figcaption>
    </figure>
  );
}

function Breakdown({ title, rows, label, currency }: { title: string; rows: (Tally & { key: string })[]; label: string; currency: string }) {
  if (rows.length === 0) return null;
  return (
    <section className="breakdown" aria-label={title}>
      <h2 className="card-title">{title}</h2>
      <table>
        <thead>
          <tr>
            <th scope="col">{label}</th>
            <th scope="col">Trades</th>
            <th scope="col">Win rate</th>
            <th scope="col">Net</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.key}>
              <th scope="row">{r.key || "None"}</th>
              <td>{r.trades}</td>
              <td>{winRateWords(r.win_rate)}</td>
              <td>
                <Money value={r.net} currency={currency} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function Dashboard({ filter }: { filter: JournalFilter }) {
  const { community } = useApp();
  const [summary, reload] = useLoad(() => community.journalSummary(filter), [community, filter.account]);
  if (summary.state === "loading") return <Loading what="your journal" />;
  if (summary.state === "failed")
    return (
      <>
        <ErrorNote message={`Your journal did not load: ${summary.message}`} />
        <button type="button" onClick={reload}>
          Try again
        </button>
      </>
    );
  const s = summary.value;
  const ccy = currencyOf(s);
  if (s.trades === 0 && s.open === 0) {
    return <p className="muted">No closed trades yet. Trades from the app arrive here by themselves once they close, and you can log a trade from elsewhere by hand.</p>;
  }
  return (
    <>
      <SummaryTiles summary={s} />
      {s.open > 0 && <p className="muted small">{s.open} still open: they count once they close.</p>}
      <EquityCurve summary={s} />
      <Breakdown title="By setup" label="Setup" currency={ccy} rows={s.by_setup.map((r) => ({ ...r, key: r.setup }))} />
      <Breakdown title="By tag" label="Tag" currency={ccy} rows={s.by_tag.map((r) => ({ ...r, key: r.tag }))} />
      <Breakdown title="By day" label="Day" currency={ccy} rows={s.by_day.map((r) => ({ ...r, key: r.day }))} />
    </>
  );
}

/** Pages of entries, newest first. */
function useEntries(filter: JournalFilter) {
  const { community } = useApp();
  const [entries, setEntries] = useState<JournalEntry[]>([]);
  const [next, setNext] = useState<PageMark | null>(null);
  const [state, setState] = useState<"loading" | "idle">("loading");
  const [error, setError] = useState<string | null>(null);
  const key = JSON.stringify(filter);

  const load = useCallback(
    (before: PageMark | null) => {
      let live = true;
      setState("loading");
      setError(null);
      community
        .journal(filter, before)
        .then((page) => {
          if (!live) return;
          setEntries((old) => (before ? [...old, ...page.entries] : page.entries));
          setNext(page.next);
          setState("idle");
        })
        .catch((e: unknown) => {
          if (!live) return;
          setError(friendlyError(e));
          setState("idle");
        });
      return () => {
        live = false;
      };
    },
    // Keyed on the filter's value, not its object: a new object each render is the same filter.
    [community, key],
  );
  useEffect(() => load(null), [load]);
  return { entries, next, state, error, more: () => next && load(next) };
}

/** `currency` is the journal's one currency when it has only one; entries do not carry their own. */
function EntryRow({ e, children, to, currency = "" }: { e: JournalEntry; children?: ReactNode; to?: string | undefined; currency?: string }) {
  const head = (
    <>
      <span className={`tag ${e.side === "sell" ? "tag-sell" : "tag-buy"}`}>{sideWords(e.side)}</span> <strong>{e.symbol}</strong>{" "}
      <span className="muted small">{e.closed_ms ? `Closed ${when(e.closed_ms)}` : `Opened ${when(e.opened_ms)}`}</span>
    </>
  );
  return (
    <li className="card entry">
      <div className="entry-head">
        <span>{to ? <Link to={to}>{head}</Link> : head}</span>
        <span className="entry-profit">
          <Money value={e.profit} currency={currency} />
        </span>
      </div>
      <p className="muted small">
        {resultWords(e.result)}
        {e.setup && ` · ${e.setup}`}
        {e.tags.length > 0 && ` · ${e.tags.join(", ")}`}
        {` · ${sourceWords(e.source)}`}
      </p>
      {children}
    </li>
  );
}

function EntryList({ filter, show, empty }: { filter: JournalFilter; show: (e: JournalEntry) => ReactNode | false; empty: string }) {
  const { entries, next, state, error, more } = useEntries(filter);
  const rows = entries.map((e) => [e, show(e)] as const).filter(([, body]) => body !== false);
  return (
    <>
      <ErrorNote message={error} />
      {state === "idle" && !error && rows.length === 0 && <p className="muted">{empty}</p>}
      <ol className="list" aria-label="Journal entries, newest first">
        {rows.map(([e, body]) => (
          <EntryRow key={e.id} e={e} to={`/journal/${e.id}`}>
            {body}
          </EntryRow>
        ))}
      </ol>
      {state === "loading" && <Loading what="journal entries" />}
      {state === "idle" && next && (
        <button type="button" onClick={more}>
          Show older entries
        </button>
      )}
    </>
  );
}

function TradesTab({ account }: { account: number | undefined }) {
  const [setup, setSetup] = useState("");
  const [tag, setTag] = useState("");
  const [source, setSource] = useState<"" | "trade" | "manual">("");
  const [applied, setApplied] = useState<JournalFilter>({ account });
  useEffect(() => setApplied((f) => ({ ...f, account })), [account]);
  const apply = (e: FormEvent) => {
    e.preventDefault();
    setApplied({ account, setup: setup.trim() || undefined, tag: tag.trim() || undefined, source: source || undefined });
  };
  return (
    <>
      <form className="toolbar" onSubmit={apply} aria-label="Filter trades">
        <Field label="Setup" value={setup} onValue={setSetup} />
        <Field label="Tag" value={tag} onValue={setTag} />
        <label className="inline-field">
          <span>From</span>
          <select value={source} onChange={(e) => setSource(e.target.value === "trade" || e.target.value === "manual" ? e.target.value : "")}>
            <option value="">Everywhere</option>
            <option value="trade">Your MT5 accounts</option>
            <option value="manual">Logged by hand</option>
          </select>
        </label>
        <button type="submit">Show these trades</button>
      </form>
      <EntryList filter={applied} show={() => null} empty="No trades match. Trades from the app arrive here once they close; clear a filter to see more." />
    </>
  );
}

function MindsetTab({ account }: { account: number | undefined }) {
  return (
    <EntryList
      filter={{ account }}
      empty="No mindset check-ins yet. Open a trade and rate how you felt before and after it."
      show={(e) =>
        e.mindset_before === null && e.mindset_after === null && e.emotions.length === 0 ? false : (
          <p className="small">
            Before {mindsetWords(e.mindset_before)} · after {mindsetWords(e.mindset_after)}
            {e.emotions.length > 0 && ` · ${e.emotions.join(", ")}`}
          </p>
        )
      }
    />
  );
}

function NotesTab({ account }: { account: number | undefined }) {
  return (
    <EntryList
      filter={{ account }}
      empty="No notes yet. Open a trade and write what you saw, what you did and what you would change."
      show={(e) => (e.notes.trim() ? <p className="small note-text">{e.notes}</p> : false)}
    />
  );
}

const TABS = ["Dashboard", "Trades", "Mindset", "Notes"] as const;
type Tab = (typeof TABS)[number];

function JournalBody({ title, above }: { title: string; above?: ReactNode }) {
  const { community } = useApp();
  const [tab, setTab] = useState<Tab>("Dashboard");
  const [account, setAccount] = useState<number | undefined>(undefined);
  const [accounts] = useLoad<JournalAccount[]>(() => community.journalAccounts(), [community]);
  const choices = accounts.state === "ready" ? accounts.value : [];
  return (
    <Page title={title} intro="Your trades, how they went and what you thought. Only you see it unless you share it.">
      {above}
      <div className="toolbar">
        <Link to="/journal/new" className="button primary">
          Log a trade
        </Link>
        <Link to="/journal/settings">Balances and sharing</Link>
        {choices.length > 0 && (
          <label className="inline-field">
            <span>Account</span>
            <select value={account ?? ""} onChange={(e) => setAccount(e.target.value ? Number(e.target.value) : undefined)}>
              <option value="">All accounts</option>
              {choices.map((a) => (
                <option key={a.account} value={a.account}>
                  #{a.account}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      <div className="segmented tabs" role="group" aria-label="Journal view">
        {TABS.map((t) => (
          <button key={t} type="button" aria-pressed={tab === t} onClick={() => setTab(t)}>
            {t}
          </button>
        ))}
      </div>
      {tab === "Dashboard" && <Dashboard filter={{ account }} />}
      {tab === "Trades" && <TradesTab account={account} />}
      {tab === "Mindset" && <MindsetTab account={account} />}
      {tab === "Notes" && <NotesTab account={account} />}
    </Page>
  );
}

/** The journal's dashboard, trades, mindset and notes. History shows it under its own name, with its views above. */
export function JournalPage({ title = "Journal", above }: { title?: string; above?: ReactNode } = {}) {
  return (
    <Gated name="journal" title={title}>
      <JournalBody title={title} above={above} />
    </Gated>
  );
}

// ---- one entry ------------------------------------------------------------------------

function Rating({ label, value, onValue }: { label: string; value: string; onValue: (v: string) => void }) {
  return (
    <fieldset className="choices">
      <legend>{label}</legend>
      <div className="segmented">
        {["1", "2", "3", "4", "5"].map((n) => (
          <button key={n} type="button" aria-pressed={value === n} onClick={() => onValue(value === n ? "" : n)}>
            {n}
          </button>
        ))}
      </div>
    </fieldset>
  );
}

function ResultChoice({ value, onValue }: { value: string; onValue: (v: string) => void }) {
  return (
    <label className="inline-field">
      <span>Result</span>
      <select value={value} onChange={(e) => onValue(e.target.value)}>
        <option value="">Read it from the profit</option>
        {RESULTS.map((r) => (
          <option key={r} value={r}>
            {resultWords(r)}
          </option>
        ))}
      </select>
    </label>
  );
}

function Screenshots({ entry, onChange }: { entry: JournalEntry; onChange: (e: JournalEntry) => void }) {
  const { community } = useApp();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const add = (ev: ChangeEvent<HTMLInputElement>) => {
    const file = ev.target.files?.[0];
    ev.target.value = "";
    if (!file) return;
    const problem = imageProblem(file, entry.images.length);
    if (problem) return setError(problem);
    setBusy(true);
    setError(null);
    community
      .addImage(entry.id, file)
      .then((image) => onChange({ ...entry, images: [...entry.images, image] }))
      .catch((e: unknown) => setError(friendlyError(e)))
      .finally(() => setBusy(false));
  };
  const remove = (id: number) => {
    setBusy(true);
    setError(null);
    community
      .removeImage(id)
      .then(() => onChange({ ...entry, images: entry.images.filter((i) => i.id !== id) }))
      .catch((e: unknown) => setError(friendlyError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section aria-label="Screenshots" className="stack">
      <h2 className="card-title">Screenshots</h2>
      {entry.images.length === 0 && <p className="muted small">No screenshots yet. Add the chart as you saw it: PNG, JPEG or WebP, up to 2 MB, six at most.</p>}
      <ul className="shots">
        {entry.images.map((img) => (
          <li key={img.id}>
            <SignedImage path={img.url} alt={`Screenshot added ${when(img.created_ms)}`} className="shot" />
            <button type="button" className="danger-outline" disabled={busy} onClick={() => remove(img.id)}>
              Remove this screenshot
            </button>
          </li>
        ))}
      </ul>
      <ErrorNote message={error} />
      {entry.images.length < 6 && (
        <label className="button">
          {busy ? "Adding…" : "Add a screenshot"}
          <input type="file" accept="image/png,image/jpeg,image/webp" className="visually-hidden" disabled={busy} onChange={add} />
        </label>
      )}
    </section>
  );
}

function EntryEditor({ initial }: { initial: JournalEntry }) {
  const { community, hub } = useApp();
  const [entry, setEntry] = useState(initial);
  const [form, setForm] = useState<EntryForm>(() => formFor(initial));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const manual = entry.source === "manual";
  const [reviewing, setReviewing] = useState(false);
  const review = useMemo(() => reviewFromJournal(entry), [entry]);
  // The brand's market bars from the hub; a late reply is dropped by the panel.
  const loadBars = useCallback<ReviewBarLoader>((symbol, tf, count, before) => hub.bars(symbol, tf, count, before), [hub]);
  const set = (k: keyof EntryForm) => (v: string) => {
    setSaved(false);
    setForm((f) => ({ ...f, [k]: v }));
  };

  const save = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    community
      .changeEntry(entry.id, entryPatch(entry, form))
      .then((next) => {
        setEntry(next);
        setForm(formFor(next));
        setSaved(true);
      })
      .catch((err: unknown) => setError(friendlyError(err)))
      .finally(() => setBusy(false));
  };

  const remove = () => {
    setBusy(true);
    setError(null);
    community
      .deleteEntry(entry.id)
      .then(() => navigate("/history"))
      .catch((err: unknown) => {
        setError(friendlyError(err));
        setBusy(false);
      });
  };

  return (
    <Page title={`${sideWords(entry.side)} ${entry.symbol}`} intro={`${sourceWords(entry.source)} · opened ${when(entry.opened_ms)}${entry.closed_ms ? ` · closed ${when(entry.closed_ms)}` : " · still open"}`}>
      <p>
        <Link to="/history">Back to History</Link>
      </p>
      <dl className="snapshot tiles">
        <StatTile label="Profit" value={entry.profit === null ? "—" : moneyWords(entry.profit)} tone={entry.profit === null ? undefined : moneyTone(entry.profit)} />
        <StatTile label="Result" value={resultWords(entry.result)} caption={entry.result_set ? "your word" : "read from the profit"} />
        <StatTile label="R" value={rWords(entry.r)} caption={entry.stop_loss === null ? "no stop recorded" : `stop ${entry.stop_loss}`} />
        <StatTile label="Lots" value={entry.lots === null ? "—" : String(entry.lots)} caption={`${entry.open_price ?? "—"} → ${entry.close_price ?? "—"}`} />
      </dl>
      {entry.open_comment && <p className="muted small">Signal: {entry.open_comment}</p>}
      {review && (
        <p>
          <button type="button" onClick={() => setReviewing(true)}>Review on chart</button>{" "}
          <span className="muted small">See the trade at the time, and replay the candles with swings and breaks as they formed.</span>
        </p>
      )}
      {review && reviewing && (
        <TradeReviewPanel
          review={review}
          title={`${sideWords(entry.side)} ${entry.symbol}`}
          digits={priceDigits([entry.open_price, entry.close_price, entry.stop_loss, entry.take_profit])}
          loadBars={loadBars}
          onClose={() => setReviewing(false)}
        />
      )}
      {!manual && <p className="muted small">The numbers come from your MT5 account and change only when it syncs. Everything below is yours to write.</p>}
      <form className="form" onSubmit={save}>
        <div className="field">
          <label htmlFor="entry-notes">Notes</label>
          <textarea id="entry-notes" rows={6} maxLength={8000} value={form.notes} onChange={(e) => set("notes")(e.target.value)} />
        </div>
        <Field label="Setup" value={form.setup} onValue={set("setup")} maxLength={60} hint="The pattern you traded, such as Breakout or Retest." />
        <ResultChoice value={form.result} onValue={set("result")} />
        {/* Mindset, feelings and tags are one level down; they start open when the trade already has any. */}
        <details open={Boolean(form.mindsetBefore || form.mindsetAfter || form.emotions || form.tags) || undefined}>
          <summary>More options</summary>
          <Rating label="Mindset before (1 low, 5 high)" value={form.mindsetBefore} onValue={set("mindsetBefore")} />
          <Rating label="Mindset after" value={form.mindsetAfter} onValue={set("mindsetAfter")} />
          <Field label="How you felt" value={form.emotions} onValue={set("emotions")} hint="Separate with commas: calm, rushed, confident." />
          <Field label="Tags" value={form.tags} onValue={set("tags")} hint="Separate with commas: London, A+." />
        </details>
        {manual && (
          <fieldset className="choices">
            <legend>The trade's numbers</legend>
            <Field label="Lots" inputMode="decimal" value={form.lots} onValue={set("lots")} />
            <Field label="Open price" inputMode="decimal" value={form.openPrice} onValue={set("openPrice")} />
            <Field label="Close price" inputMode="decimal" value={form.closePrice} onValue={set("closePrice")} />
            <Field label="Stop" inputMode="decimal" value={form.stopLoss} onValue={set("stopLoss")} />
            <Field label="Target" inputMode="decimal" value={form.takeProfit} onValue={set("takeProfit")} />
            <Field label="Profit or loss" inputMode="decimal" value={form.profit} onValue={set("profit")} hint="Net, in the account's currency. Use a minus for a loss." />
          </fieldset>
        )}
        <ErrorNote message={error} />
        {saved && <Notice>Saved.</Notice>}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Saving…" : "Save"}
        </button>
      </form>
      <Screenshots entry={entry} onChange={setEntry} />
      {manual && (
        <div className="row-actions">
          {confirmDelete ? (
            <>
              <button type="button" className="danger" disabled={busy} onClick={remove}>
                Delete this entry
              </button>
              <button type="button" onClick={() => setConfirmDelete(false)}>
                Keep it as it is
              </button>
            </>
          ) : (
            <button type="button" className="danger-outline" onClick={() => setConfirmDelete(true)}>
              Delete…
            </button>
          )}
        </div>
      )}
    </Page>
  );
}

function EntryBody({ id }: { id: number }) {
  const { community } = useApp();
  const [entry] = useLoad(() => community.entry(id), [community, id]);
  if (entry.state === "loading") return <Loading what="this entry" />;
  if (entry.state === "failed")
    return (
      <Page title="Journal entry">
        <ErrorNote message={entry.message} />
        <Link to="/history">Back to History</Link>
      </Page>
    );
  return <EntryEditor key={entry.value.id} initial={entry.value} />;
}

export function JournalEntryPage({ id }: { id: number }) {
  return (
    <Gated name="journal" title="Journal entry">
      <EntryBody id={id} />
    </Gated>
  );
}

// ---- log a trade ------------------------------------------------------------------------

function localInput(ms: number): string {
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 16);
}

function LogTrade() {
  const { community } = useApp();
  const [symbol, setSymbol] = useState("");
  const [side, setSide] = useState<"buy" | "sell">("buy");
  const [opened, setOpened] = useState(() => localInput(Date.now()));
  const [closed, setClosed] = useState("");
  const [account, setAccount] = useState("");
  const [lots, setLots] = useState("");
  const [openPrice, setOpenPrice] = useState("");
  const [closePrice, setClosePrice] = useState("");
  const [stop, setStop] = useState("");
  const [target, setTarget] = useState("");
  const [profit, setProfit] = useState("");
  const [setup, setSetup] = useState("");
  const [result, setResult] = useState("");
  const [notes, setNotes] = useState("");
  const [tags, setTags] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const openedMs = new Date(opened).getTime();
    if (!symbol.trim()) return setError("Enter the market, such as XAUUSD.");
    if (!Number.isFinite(openedMs)) return setError("Enter when the trade opened.");
    const entry: NewEntry = { symbol: symbol.trim().toUpperCase(), side, opened_ms: openedMs };
    const closedMs = closed ? new Date(closed).getTime() : NaN;
    if (Number.isFinite(closedMs)) entry.closed_ms = closedMs;
    const num = (s: string, put: (n: number) => void) => {
      const n = typedNumber(s);
      if (n !== undefined) put(n);
    };
    num(account, (n) => (entry.account = Math.trunc(n)));
    num(lots, (n) => (entry.lots = n));
    num(openPrice, (n) => (entry.open_price = n));
    num(closePrice, (n) => (entry.close_price = n));
    num(stop, (n) => (entry.stop_loss = n));
    num(target, (n) => (entry.take_profit = n));
    num(profit, (n) => (entry.profit = n));
    if (setup.trim()) entry.setup = setup.trim();
    if (result) entry.result = result;
    if (notes.trim()) entry.notes = notes;
    const t = splitList(tags);
    if (t.length) entry.tags = t;
    setBusy(true);
    setError(null);
    community
      .logTrade(entry)
      .then((made) => navigate(`/journal/${made.id}`))
      .catch((err: unknown) => {
        setError(friendlyError(err));
        setBusy(false);
      });
  };

  return (
    <Page title="Log a trade" intro="For a trade from somewhere the app does not see. Trades on your MT5 accounts arrive by themselves.">
      <form className="form" onSubmit={submit}>
        <Field label="Market" value={symbol} onValue={setSymbol} placeholder="EURUSD" autoCapitalize="characters" required />
        <fieldset className="choices">
          <legend>Direction</legend>
          <div className="segmented">
            <button type="button" aria-pressed={side === "buy"} onClick={() => setSide("buy")}>
              ▲ Buy
            </button>
            <button type="button" aria-pressed={side === "sell"} onClick={() => setSide("sell")}>
              ▼ Sell
            </button>
          </div>
        </fieldset>
        <Field label="Opened" type="datetime-local" value={opened} onValue={setOpened} required />
        <Field label="Closed" type="datetime-local" value={closed} onValue={setClosed} hint="Leave blank while it is still open." />
        <Field label="MT5 account number" inputMode="numeric" value={account} onValue={setAccount} hint="Optional." />
        <Field label="Lots" inputMode="decimal" value={lots} onValue={setLots} />
        <Field label="Open price" inputMode="decimal" value={openPrice} onValue={setOpenPrice} />
        <Field label="Close price" inputMode="decimal" value={closePrice} onValue={setClosePrice} />
        <Field label="Stop" inputMode="decimal" value={stop} onValue={setStop} />
        <Field label="Target" inputMode="decimal" value={target} onValue={setTarget} />
        <Field label="Profit or loss" inputMode="decimal" value={profit} onValue={setProfit} hint="Net, in the account's currency. Use a minus for a loss." />
        <Field label="Setup" value={setup} onValue={setSetup} maxLength={60} />
        <ResultChoice value={result} onValue={setResult} />
        <Field label="Tags" value={tags} onValue={setTags} hint="Separate with commas." />
        <div className="field">
          <label htmlFor="log-notes">Notes</label>
          <textarea id="log-notes" rows={5} maxLength={8000} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </div>
        <ErrorNote message={error} />
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Logging…" : "Log this trade"}
        </button>
      </form>
    </Page>
  );
}

export function LogTradePage() {
  return (
    <Gated name="journal" title="Log a trade">
      <LogTrade />
    </Gated>
  );
}

// ---- balances and sharing ------------------------------------------------------------------

function Balances() {
  const { community, hub } = useApp();
  const [balances, reload] = useLoad(() => community.journalAccounts(), [community]);
  const [linked] = useLoad<Account[]>(() => hub.accounts(), [hub]);
  const [account, setAccount] = useState("");
  const [amount, setAmount] = useState("");
  const [currency, setCurrency] = useState("GBP");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);

  const save = (e: FormEvent) => {
    e.preventDefault();
    const login = typedNumber(account);
    const start = typedNumber(amount);
    if (login === undefined || login <= 0) return setError("Enter the MT5 account number.");
    if (start === undefined) return setError("Enter the balance the account started with.");
    setBusy(true);
    setError(null);
    setDone(null);
    community
      .setBalance(Math.trunc(login), start, currency)
      .then(() => {
        setDone(`Starting balance for #${Math.trunc(login)} saved. The curve now starts from it.`);
        setAccount("");
        setAmount("");
        reload();
      })
      .catch((err: unknown) => setError(friendlyError(err)))
      .finally(() => setBusy(false));
  };

  return (
    <section className="card" aria-label="Starting balances">
      <h2 className="card-title">Starting balances</h2>
      <p className="muted small">The equity curve starts from each account's starting balance. Set one for every MT5 account you trade.</p>
      {balances.state === "loading" && <Loading what="your balances" />}
      {balances.state === "failed" && <ErrorNote message={balances.message} />}
      {balances.state === "ready" && balances.value.length === 0 && <p className="muted small">None set yet.</p>}
      {balances.state === "ready" && balances.value.length > 0 && (
        <ul className="list">
          {balances.value.map((b) => (
            <li key={b.account} className="row-between">
              <span>#{b.account}</span>
              <span>
                {plain(b.starting_balance)} {b.currency}
              </span>
              <button type="button" onClick={() => (setAccount(String(b.account)), setAmount(String(b.starting_balance)), setCurrency(b.currency || "GBP"))}>
                Change
              </button>
            </li>
          ))}
        </ul>
      )}
      <form className="form" onSubmit={save} aria-label="Set a starting balance">
        <Field
          label="MT5 account number"
          inputMode="numeric"
          value={account}
          onValue={setAccount}
          list="journal-logins"
          hint={linked.state === "ready" && linked.value.length > 0 ? `Your linked accounts: ${linked.value.map((a) => a.login).join(", ")}` : undefined}
        />
        {linked.state === "ready" && (
          <datalist id="journal-logins">
            {linked.value.map((a) => (
              <option key={a.id} value={a.login} />
            ))}
          </datalist>
        )}
        <Field label="Starting balance" inputMode="decimal" value={amount} onValue={setAmount} />
        <Field label="Currency" value={currency} onValue={setCurrency} maxLength={3} />
        <ErrorNote message={error} />
        {done && <Notice>{done}</Notice>}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Saving…" : "Set a starting balance"}
        </button>
      </form>
    </section>
  );
}

function Sharing() {
  const { community, user } = useApp();
  const [shares, reload] = useLoad(() => community.shares(), [community]);
  // There is no member search for members: offer the brand's traders and
  // chart sharers, the members the hub lists.
  const [people] = useLoad<Person[]>(async () => {
    const [traders, providers] = await Promise.all([community.traders().catch(() => []), community.providers().catch(() => [])]);
    const byId = new Map<number, Person>();
    for (const p of [...traders, ...providers]) if (p.id !== user?.id) byId.set(p.id, { id: p.id, name: p.name });
    return [...byId.values()].sort((a, b) => a.name.localeCompare(b.name));
  }, [community, user?.id]);
  const [pick, setPick] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = (p: Promise<void>) => {
    setBusy(true);
    setError(null);
    p.then(reload)
      .catch((e: unknown) => setError(friendlyError(e)))
      .finally(() => setBusy(false));
  };

  const sharedWith = shares.state === "ready" ? shares.value.shared_with : [];
  const offer = people.state === "ready" ? people.value.filter((p) => !sharedWith.some((s) => s.id === p.id)) : [];

  return (
    <section className="card" aria-label="Sharing">
      <h2 className="card-title">Sharing</h2>
      <p className="muted small">Let a coach or a trader at your brand read your journal. They cannot change it, and you can take it back at any time.</p>
      {shares.state === "loading" && <Loading what="who can read your journal" />}
      {shares.state === "failed" && <ErrorNote message={shares.message} />}
      {shares.state === "ready" && (
        <>
          {sharedWith.length === 0 ? (
            <p className="muted small">Nobody can read your journal. It is private to you.</p>
          ) : (
            <ul className="list">
              {sharedWith.map((p) => (
                <li key={p.id} className="row-between">
                  <span>{p.name || `Member ${p.id}`} can read it</span>
                  <button type="button" className="danger-outline" disabled={busy} onClick={() => run(community.unshare(p.id))}>
                    Stop sharing with {p.name || "them"}
                  </button>
                </li>
              ))}
            </ul>
          )}
          {offer.length > 0 ? (
            <div className="toolbar">
              <label className="inline-field">
                <span>Share with</span>
                <select value={pick} onChange={(e) => setPick(e.target.value)}>
                  <option value="">Choose a trader</option>
                  {offer.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name || `Member ${p.id}`}
                    </option>
                  ))}
                </select>
              </label>
              <button type="button" className="primary" disabled={busy || !pick} onClick={() => run(community.share(Number(pick)).then(() => setPick("")))}>
                Share my journal
              </button>
            </div>
          ) : (
            people.state === "ready" && <p className="muted small">You can share with your brand's traders once they are listed.</p>
          )}
          <h3 className="card-title">Shared with you</h3>
          {shares.value.shared_to_me.length === 0 ? (
            <p className="muted small">Nobody has shared their journal with you.</p>
          ) : (
            <ul className="list">
              {shares.value.shared_to_me.map((p) => (
                <li key={p.id}>
                  <Link to={`/journals/${p.id}`}>{p.name || `Member ${p.id}`}'s journal</Link>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      <ErrorNote message={error} />
    </section>
  );
}

export function JournalSettingsPage() {
  return (
    <Gated name="journal" title="Balances and sharing">
      <Page title="Balances and sharing">
        <p>
          <Link to="/history">Back to History</Link>
        </p>
        <Balances />
        <Sharing />
      </Page>
    </Gated>
  );
}

// ---- a journal shared with me ---------------------------------------------------------------

function Shared({ owner }: { owner: number }) {
  const { community } = useApp();
  const [journal] = useLoad(() => community.sharedJournal(owner), [community, owner]);
  if (journal.state === "loading") return <Loading what="the shared journal" />;
  if (journal.state === "failed")
    return (
      <Page title="Shared journal">
        <p>This journal is not shared with you, or no longer is.</p>
        <Link to="/journal/settings">Journals shared with you</Link>
      </Page>
    );
  const j = journal.value;
  return (
    <Page title={`${j.owner.name || "A member"}'s journal`} intro="Shared with you to read. Only they can change it.">
      <SummaryTiles summary={j.summary} />
      <EquityCurve summary={j.summary} />
      {j.entries.length === 0 ? (
        <p className="muted">No trades in it yet.</p>
      ) : (
        <ol className="list" aria-label="Their entries, newest first">
          {j.entries.map((e) => (
            <EntryRow key={e.id} e={e} currency={currencyOf(j.summary)}>
              {(e.mindset_before !== null || e.mindset_after !== null) && (
                <p className="small">
                  Mindset before {mindsetWords(e.mindset_before)} · after {mindsetWords(e.mindset_after)}
                </p>
              )}
              {e.notes && <p className="small note-text">{e.notes}</p>}
              {e.images.map((img) => (
                <SignedImage key={img.id} path={`/v1/journals/${owner}/images/${img.id}`} alt={`Screenshot from ${day(e.opened_ms)}`} className="shot" />
              ))}
            </EntryRow>
          ))}
        </ol>
      )}
    </Page>
  );
}

export function SharedJournalPage({ id }: { id: number }) {
  return (
    <Gated name="journal" title="Shared journal">
      <Shared owner={id} />
    </Gated>
  );
}
