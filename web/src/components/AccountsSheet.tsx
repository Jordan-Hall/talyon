// Accounts, in one place: pick the one in use, add an MT5 or paper account,
// log in, arm and disarm. The chip in every page's header opens it.
import { useCallback, useEffect, useState } from "react";

import { nullable, object, str, withDefault } from "../api/decode";
import { friendlyError, Problem } from "../api/http";
import { nativeSocketCapability } from "../api/native-socket";
import { PaperApi, type PaperAccount } from "../api/paper";
import { accountKind, accountLabel, type DeskAccount } from "../api/paper-desk";
import { useApp } from "../app/context";
import { Link, navigate } from "../app/router";
import { siteOf } from "../api/types";
import { ArmedAccounts } from "../trading/ArmedAccounts";
import { useDesk, useDeskLive, type AccountsView } from "../trading/desk";
import { automates, loginProblem } from "../trading/desk-store";
import { formatMoney } from "../trading/format";
import { DEFAULT_LOCAL_RELAY_URL, readLocalRelayUrl, writeLocalRelayUrl } from "../trading/local-relay";
import { ErrorNote, Field, useSubmit } from "../ui/ui";
import { Sheet } from "../ui/Sheet";
import { Mt5ServerPicker, type PickedServer } from "./Mt5ServerPicker";

type Go = (view: AccountsView) => void;
const MOST_PAPER = 10;
const TITLES: Record<AccountsView["at"], string> = {
  list: "Accounts", add: "Add an account", mt5: "Find your broker", other: "FIX or cTrader account", paper: "New paper account", manage: "", login: "Log in to MT5", arm: "Arm the engine",
};

/** Whether this account is the one in use, and the words for what choosing it leaves. */
function leaving(current: DeskAccount | null): string | null {
  if (!current || current.paper) return null;
  return `This logs out of ${accountLabel(current)} in this browser. Stops already at the broker still hold.`;
}

function Kind({ account }: { account: DeskAccount }) {
  const kind = accountKind(account);
  return <span className={`account-kind is-${kind === "Real money" ? "real" : kind.toLowerCase()}`}>{kind}</span>;
}

function List({ go }: { go: Go }) {
  const { desk, accounts, account: current, link, problem } = useDesk();
  const { state } = useDeskLive();
  const [asking, setAsking] = useState<DeskAccount | null>(null);
  const choose = useSubmit(async () => { if (asking) await take(asking); });
  const [error, setError] = useState<string | null>(null);
  const take = async (a: DeskAccount) => {
    setError(null);
    await desk.usePaper(a);
    desk.shut();
  };
  const pick = (a: DeskAccount) => {
    if (a.id === current?.id) return desk.shut();
    if (!a.paper) return go({ at: "login", id: a.id });
    if (leaving(current)) return setAsking(a);
    take(a).catch((e: unknown) => setError(friendlyError(e)));
  };
  const busy = link.state === "connecting";
  return (
    <>
      {link.state === "lost" && <p role="alert" className="error">{link.words}</p>}
      {accounts === null && !problem && <p role="status" className="muted">Loading your accounts…</p>}
      <ErrorNote message={problem || error} />
      {problem && <button type="button" onClick={() => void desk.reload()}>Try again</button>}
      {accounts?.length === 0 && <p className="muted">No account yet. Add one to start.</p>}
      {accounts && accounts.length > 0 && (
        <ul className="sheet-list">
          {accounts.map((a) => {
            const here = a.id === current?.id;
            const equity = here && state ? formatMoney(state.equity, state.currency) : a.paper ? formatMoney(a.paper.equity, a.paper.currency) : "";
            return (
              <li key={a.id}>
                <button type="button" className="sheet-row" aria-current={here || undefined} disabled={busy} onClick={() => pick(a)}>
                  <span>
                    <strong>{here ? "✓ " : ""}{a.paper ? a.paper.name : a.broker || a.server}</strong>
                    <span className="muted small">{[a.paper ? "Pretend money" : `${a.login}, ${a.server}`, equity].filter(Boolean).join(", ")}</span>
                  </span>
                  <Kind account={a} />
                </button>
                <button type="button" aria-label={`Manage ${accountLabel(a)}`} onClick={() => go({ at: "manage", id: a.id })}>Manage</button>
              </li>
            );
          })}
        </ul>
      )}
      {busy && <p role="status" className="muted">Opening {accountLabel(link.account)}…</p>}
      {asking && (
        <div className="sheet-ask" role="group" aria-label={`Switch to ${accountLabel(asking)}?`}>
          <p><strong>Switch to {accountLabel(asking)}?</strong> {leaving(current)}</p>
          <ErrorNote message={choose.error} />
          <div className="sheet-actions">
            <button type="button" onClick={() => setAsking(null)}>Stay here</button>
            <button type="button" className="primary" disabled={choose.busy} onClick={() => choose.submit()}>Switch account</button>
          </div>
        </div>
      )}
      <button type="button" className={accounts?.length ? "" : "primary"} onClick={() => go({ at: "add" })}>+ Add an account</button>
      {current && !current.paper && <ArmRow go={go} />}
      <ArmedAccounts />
    </>
  );
}

function ArmRow({ go }: { go: Go }) {
  const { desk, link } = useDesk();
  const { state, streaming } = useDeskLive();
  const disarm = useSubmit(() => desk.control("/disarm"));
  if (link.state === "reconnecting") return <p role="status" className="muted">Reconnecting to your broker…</p>;
  if (!state) return <p role="status" className="muted">Reading the account…</p>;
  const { armed, find_only, transport_up } = state.engine;
  return (
    <>
      <div className="sheet-split">
        <span>
          <strong>{armed ? "● Armed" : "○ Disarmed"}</strong>
          <span className="muted small">
            {armed ? (automates(link) ? "The desk may place and change orders on its own." : "Orders you send from this browser reach your broker. Nothing here trades on its own.") : find_only ? "This is a read-only (investor) login. It can't trade." : "No order can be sent. Stops at the broker still hold."}
          </span>
        </span>
        {armed
          ? <button type="button" disabled={disarm.busy} onClick={() => disarm.submit()}>Disarm</button>
          : <button type="button" className="primary" disabled={find_only || !transport_up || !streaming} onClick={() => go({ at: "arm" })}>Arm the engine…</button>}
      </div>
      <ErrorNote message={disarm.error} />
    </>
  );
}

const lease = object({ device_name: withDefault(nullable(str), null) });

function Arm() {
  const { hub } = useApp();
  const { desk, account, link } = useDesk();
  const { state } = useDeskLive();
  const [read, setRead] = useState(false);
  const [real, setReal] = useState(false);
  const [holder, setHolder] = useState<string | null>(null);
  const [unchecked, setUnchecked] = useState(false);
  const login = state?.login, server = state?.server;
  useEffect(() => {
    if (!login || !server) return;
    let live = true;
    hub.call(`/v1/me/account-lease?login=${encodeURIComponent(String(login))}&server=${encodeURIComponent(server)}`, lease)
      .then((l) => { if (live) setHolder(l.device_name?.trim() || null); }, () => { if (live) setUnchecked(true); });
    return () => { live = false; };
  }, [hub, login, server]);
  const isReal = state?.account_mode === "real" || account?.mode === "real";
  const arm = useSubmit(async () => {
    await desk.control("/arm", { warning_read: read, real_account: real });
    desk.shut();
  });
  if (!account || !state) return <p role="status" className="muted">Reading the account…</p>;
  return (
    <form onSubmit={arm.submit}>
      <p>
        {automates(link)
          ? <>Signals set to Auto, strategies that are on, breakeven and trailing will place and change orders on <strong>{accountLabel(account)}</strong> without asking.</>
          : <>Orders you send from this browser will go to <strong>{accountLabel(account)}</strong>. Nothing here trades on its own: Auto signals, strategies, breakeven and trailing run in the phone and desktop apps.</>}
        {" "}Losses at the broker can be larger than you planned.
      </p>
      {holder && <p className="notice">Armed now on {holder}. Disarm it there first, or arming here can be refused.</p>}
      {unchecked && <p className="muted small">Could not check whether another device is armed. The engine checks again as it arms.</p>}
      <label className="sheet-check"><input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} /> I have read this</label>
      {isReal && <label className="sheet-check"><input type="checkbox" checked={real} onChange={(e) => setReal(e.target.checked)} /> I understand this is real money</label>}
      <ErrorNote message={arm.error} />
      <div className="sheet-actions">
        <button type="button" onClick={() => desk.open()}>Not now</button>
        <button type="submit" className="primary" disabled={arm.busy || !read || (isReal && !real)}>{arm.busy ? "Arming…" : "Arm the engine"}</button>
      </div>
    </form>
  );
}

function Add({ go }: { go: Go }) {
  const { accounts } = useDesk();
  const full = (accounts?.filter((a) => a.paper).length ?? 0) >= MOST_PAPER;
  const row = (title: string, words: string, view: AccountsView, off = false) => (
    <li>
      <button type="button" className="sheet-row" disabled={off} onClick={() => go(view)}>
        <span><strong>{title}</strong><span className="muted small">{words}</span></span><span className="chevron" aria-hidden="true">›</span>
      </button>
    </li>
  );
  return (
    <ul className="sheet-list">
      {row("MT5 account", "Demo or real. Find your broker, then sign in.", { at: "mt5" })}
      {row("New paper account", full ? `You have ${MOST_PAPER}, the most there can be. Remove one first.` : "Pretend money at live prices. Nothing reaches a broker.", { at: "paper" }, full)}
      {row("FIX or cTrader account", "Keep its number here. Talyon can't trade it yet.", { at: "other" })}
    </ul>
  );
}

const onlyDigits = (login: string): number => {
  const n = Number(login.trim());
  if (!/^\d{1,15}$/.test(login.trim()) || n <= 0) throw new Problem("The account number is the digits MT5 shows as your login.");
  return n;
};
const Mode = ({ mode, onMode, words }: { mode: "demo" | "real"; onMode: (m: "demo" | "real") => void; words: string }) => (
  <fieldset className="choices">
    <legend>{words}</legend>
    {([["demo", "Demo"], ["real", "Real money"]] as const).map(([m, label]) => (
      <label key={m} className="choice"><input type="radio" name="mode" checked={mode === m} onChange={() => onMode(m)} /> {label}</label>
    ))}
  </fieldset>
);

/** The password box, and a one-time code for the brokers that ask for one. */
function Secrets({ password, otp, onPassword, onOtp }: { password: string; otp: string; onPassword: (v: string) => void; onOtp: (v: string) => void }) {
  const { desk } = useDesk();
  const direct = nativeSocketCapability().available;
  const [savedRelay, setSavedRelay] = useState<string | null>(() => readLocalRelayUrl());
  const [relayDraft, setRelayDraft] = useState(() => readLocalRelayUrl() ?? "");
  const [relayError, setRelayError] = useState<string | null>(null);

  const saveRelay = () => {
    setRelayError(null);
    try {
      const next = writeLocalRelayUrl(relayDraft);
      setSavedRelay(next);
      setRelayDraft(next ?? "");
    } catch (e) {
      setRelayError(friendlyError(e));
    }
  };
  const clearRelay = () => {
    setRelayError(null);
    writeLocalRelayUrl("");
    setSavedRelay(null);
    setRelayDraft("");
  };

  return (
    <>
      <Field label="MT5 password" type="password" autoComplete="off" required value={password} onValue={onPassword} />
      <details><summary>My broker asks for a one-time code</summary><Field label="One-time code" inputMode="numeric" autoComplete="off" value={otp} onValue={onOtp} /></details>
      {direct ? (
        <p className="muted small">
          This installed app connects straight to your broker with no relay in between. Read-only investor passwords also work if you want to check your account first.
        </p>
      ) : (
        <>
          <p className="muted small">
            {savedRelay ? (
              <>Using your local relay (<code>{savedRelay}</code>). Zero broker traffic passes through our server. </>
            ) : (
              <>Your password stays inside browser WebAssembly and is never sent in an HTTP request. Because browsers cannot open raw TCP sockets, encrypted bytes pass through a blind relay that cannot read your password or orders. </>
            )}
            Read-only investor passwords work too, or{" "}
            <Link to="/app" onClick={() => desk.shut()}>
              use the desktop, phone, or Chrome installed app
            </Link>{" "}
            for a direct connection with no relay at all.
          </p>
          <details open={Boolean(savedRelay)}>
            <summary>Use my own local relay</summary>
            <div className="stack">
              <p className="muted small">
                Run{" "}
                <a href="/local-relay.mjs" download="local-relay.mjs">
                  local-relay.mjs
                </a>{" "}
                with <code>node local-relay.mjs</code> on this device, then enter its loopback URL below so not even encrypted bytes cross our server.
              </p>
              <Field
                label="Local relay URL"
                type="url"
                autoComplete="off"
                placeholder={DEFAULT_LOCAL_RELAY_URL}
                value={relayDraft}
                onValue={(v) => {
                  setRelayDraft(v);
                  setRelayError(null);
                }}
              />
              {relayError && <ErrorNote message={relayError} />}
              <div className="row">
                <button type="button" className="btn-secondary" onClick={saveRelay}>
                  Save relay
                </button>
                {savedRelay && (
                  <button type="button" className="btn-ghost" onClick={clearRelay}>
                    Use default blind relay
                  </button>
                )}
              </div>
            </div>
          </details>
        </>
      )}
    </>
  );
}

/** Logs in, with the password gone from the page the moment it is used. */
function useLogin() {
  const { desk } = useDesk();
  const [password, setPassword] = useState("");
  const [otp, setOtp] = useState("");
  const login = async (account: DeskAccount) => {
    const secret = password, code = otp.trim();
    setPassword(""); setOtp("");
    try { await desk.connect(account, secret, code || undefined); }
    catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return;
      throw new Problem(loginProblem(e, account.server));
    }
    desk.shut();
  };
  return { login, password, fields: <Secrets password={password} otp={otp} onPassword={setPassword} onOtp={setOtp} /> };
}

function Mt5() {
  const { hub } = useApp();
  const { desk, accounts, account: current } = useDesk();
  const [picked, setPicked] = useState<PickedServer | null>(null);
  const [number, setNumber] = useState("");
  const [mode, setMode] = useState<"demo" | "real">("demo");
  const search = useCallback((q: string) => hub.searchMt5Servers(q), [hub]);
  const { login, password, fields } = useLogin();
  const add = useSubmit(async () => {
    if (!picked) return;
    const n = onlyDigits(number);
    const known = accounts?.find((a) => !a.paper && a.login === n && a.server === picked.name);
    const account = known ?? (await hub.addAccount({ login: n, server: picked.name, mode, ...(picked.company ? { broker: picked.company } : {}) }));
    if (!known) await desk.reload();
    await login(account);
  });
  return (
    <form onSubmit={add.submit} noValidate>
      <Mt5ServerPicker search={search} picked={picked} onPick={(s) => { setPicked(s); if (s) setMode(s.mode); }} />
      {picked && (
        <>
          <Field label="Account number" inputMode="numeric" autoComplete="off" required value={number} onValue={setNumber} />
          {fields}
          <Mode mode={mode} onMode={setMode} words="Account type, guessed from the server name" />
          {leaving(current) && <p className="muted small">{leaving(current)}</p>}
          <ErrorNote message={add.error} />
          <button type="submit" className="primary" disabled={add.busy || !number.trim() || !password}>{add.busy ? "Logging in…" : "Log in"}</button>
        </>
      )}
    </form>
  );
}

function LogIn({ account }: { account: DeskAccount }) {
  const { account: current, link } = useDesk();
  const { login, password, fields } = useLogin();
  const go = useSubmit(() => login(account));
  return (
    <form onSubmit={go.submit} noValidate>
      <div className="sheet-split"><span><strong>{account.login}</strong><span className="muted small">{account.server}</span></span><Kind account={account} /></div>
      {link.state === "lost" && link.account.id === account.id && <p role="alert" className="error">{link.words}</p>}
      {fields}
      {leaving(current) && <p className="muted small">{leaving(current)}</p>}
      <ErrorNote message={go.error} />
      <button type="submit" className="primary" disabled={go.busy || !password}>{go.busy ? "Logging in…" : "Log in"}</button>
    </form>
  );
}

function Other({ go }: { go: Go }) {
  const { hub } = useApp();
  const { desk } = useDesk();
  const [kind, setKind] = useState<"FIX-4.4" | "cTrader">("FIX-4.4");
  const [number, setNumber] = useState("");
  const [server, setServer] = useState("");
  const [mode, setMode] = useState<"demo" | "real">("demo");
  const link = useSubmit(async () => {
    const at = server.trim();
    if (!at) throw new Problem("Enter the broker's address.");
    await hub.addAccount({ login: onlyDigits(number), server: at, mode, broker: kind });
    await desk.reload();
    go({ at: "list" });
  });
  return (
    <form onSubmit={link.submit} noValidate>
      <fieldset className="choices">
        <legend>Platform</legend>
        {(["FIX-4.4", "cTrader"] as const).map((k) => (
          <label key={k} className="choice"><input type="radio" name="kind" checked={kind === k} onChange={() => setKind(k)} /> {k === "cTrader" ? "cTrader" : "FIX API"}</label>
        ))}
      </fieldset>
      <Field label={kind === "cTrader" ? "cTrader account ID (digits)" : "Account or sender ID (digits)"} inputMode="numeric" autoComplete="off" value={number} onValue={setNumber} />
      <Field label="Broker address" autoComplete="off" value={server} onValue={setServer} hint={kind === "cTrader" ? "For example live.ctraderapi.com:5035" : "For example fix-trade.broker.com:5201"} />
      <Mode mode={mode} onMode={setMode} words="Account type" />
      <p className="muted small">No password or secret is asked for here.</p>
      <ErrorNote message={link.error} />
      <button type="submit" className="primary" disabled={link.busy || !number.trim() || !server.trim()}>{link.busy ? "Linking…" : "Link account"}</button>
    </form>
  );
}

const PRESETS = [
  { label: "10k personal", words: "No limits", name: "10k personal", balance: "10000", day: "", total: "", target: "" },
  { label: "100k prop", words: "5% a day, 10% in all", name: "100k prop", balance: "100000", day: "5", total: "10", target: "10" },
  { label: "50k prop", words: "4% a day, 8% in all", name: "50k prop", balance: "50000", day: "4", total: "8", target: "8" },
] as const;
const LEVERAGES = [10, 30, 100, 200, 500, 1000];
const CURRENCIES = ["USD", "GBP", "EUR"] as const;

/** A number within limits, or the sentence that says what is wrong with it. Empty is none where that is allowed. */
function within(text: string, name: string, low: number, high: number, empty?: number): number {
  if (!text.trim() && empty !== undefined) return empty;
  const n = Number(text);
  if (!text.trim() || !Number.isFinite(n) || n < low || n > high) throw new Problem(`${name} must be between ${low.toLocaleString("en-GB")} and ${high.toLocaleString("en-GB")}${empty !== undefined ? ", or empty for none" : ""}.`);
  return n;
}

function PaperForm({ edit, go }: { edit: PaperAccount | undefined; go: Go }) {
  const { hub } = useApp();
  const { desk, account: current } = useDesk();
  const pct = (v: number | undefined) => (v ? String(v) : "");
  const [name, setName] = useState(edit?.name ?? "10k personal");
  const [balance, setBalance] = useState(edit ? String(edit.balance) : "10000");
  const [currency, setCurrency] = useState<(typeof CURRENCIES)[number]>(CURRENCIES.find((c) => c === edit?.currency) ?? "USD");
  const [leverage, setLeverage] = useState(String(edit?.leverage || 100));
  const [day, setDay] = useState(pct(edit?.daily_dd_limit_pct));
  const [total, setTotal] = useState(pct(edit?.max_dd_limit_pct));
  const [target, setTarget] = useState(pct(edit?.profit_target_pct));
  const save = useSubmit(async () => {
    if (!name.trim()) throw new Problem("Give the account a name.");
    const cash = within(balance, "The balance", 100, 10_000_000);
    const body = {
      name: name.trim(), currency, leverage: Math.round(within(leverage, "Leverage", 1, 2000)),
      daily_dd_limit_pct: within(day, "The daily loss limit", 0.1, 100, 0), max_dd_limit_pct: within(total, "The total loss limit", 0.1, 100, 0), profit_target_pct: within(target, "The profit target", 0.1, 1000, 0),
    };
    const api = new PaperApi(hub);
    if (edit) {
      // The balance is sent only when it was changed: it may have moved since this form opened.
      await api.update(edit.id, { ...body, ...(cash === edit.balance ? {} : { balance: cash }) });
      await desk.reload();
      return go({ at: "manage", id: -edit.id });
    }
    const before = new Set(desk.getView().accounts?.map((a) => a.id));
    await api.create({ ...body, starting_balance: cash });
    const made = (await desk.reload()).find((a) => a.paper && !before.has(a.id));
    if (!made) return go({ at: "list" });
    // The account exists now, whatever opening it does.
    try { await desk.usePaper(made); desk.shut(); } catch { go({ at: "list" }); }
  });
  return (
    <form onSubmit={save.submit} noValidate>
      {!edit && (
        <div className="chips" role="group" aria-label="Start from">
          {PRESETS.map((p) => (
            <button key={p.label} type="button" className="chip" aria-pressed={name === p.name && balance === p.balance && day === p.day && total === p.total}
              onClick={() => { setName(p.name); setBalance(p.balance); setDay(p.day); setTotal(p.total); setTarget(p.target); }}>
              {p.label}<span className="muted small"> {p.words}</span>
            </button>
          ))}
        </div>
      )}
      <Field label="Name" maxLength={60} value={name} onValue={setName} />
      <div className="sheet-pair">
        <Field label={edit ? "Balance" : "Starting balance"} inputMode="decimal" value={balance} onValue={setBalance} />
        <label className="field">Currency
          <select value={currency} disabled={!!edit} onChange={(e) => setCurrency(CURRENCIES.find((c) => c === e.target.value) ?? "USD")}>{CURRENCIES.map((c) => <option key={c}>{c}</option>)}</select>
        </label>
      </div>
      <Field label="Leverage, 1 to" inputMode="numeric" value={leverage} onValue={setLeverage} />
      <div className="chips" role="group" aria-label="Common leverage">
        {LEVERAGES.map((l) => <button key={l} type="button" className="chip" aria-pressed={leverage === String(l)} onClick={() => setLeverage(String(l))}>{l}</button>)}
      </div>
      <p className="muted small">Limits like a prop firm's. Leave them empty for none.</p>
      <div className="sheet-pair is-three">
        <Field label="Daily loss, %" inputMode="decimal" value={day} onValue={setDay} />
        <Field label="Total loss, %" inputMode="decimal" value={total} onValue={setTotal} />
        <Field label="Target, %" inputMode="decimal" value={target} onValue={setTarget} />
      </div>
      {!edit && leaving(current) && <p className="muted small">{leaving(current)}</p>}
      <ErrorNote message={save.error} />
      <button type="submit" className="primary" disabled={save.busy}>{save.busy ? "Saving…" : edit ? "Save" : "Create and use it"}</button>
    </form>
  );
}

const pct = (v: number) => `${v.toFixed(2)}%`;
const PAPER_STATUS: Record<string, string> = { active: "Running", breached: "✕ Limit broken. Reset it to trade again.", passed: "✓ Target reached" };

function Manage({ account, go }: { account: DeskAccount; go: Go }) {
  const { hub, brand } = useApp();
  const { desk, account: current } = useDesk();
  const [asking, setAsking] = useState<"reset" | "remove" | null>(null);
  const paper = account.paper, here = current?.id === account.id;
  const act = useSubmit(async () => {
    if (asking === "reset" && paper) await new PaperApi(hub).reset(paper.id);
    else if (asking === "remove") {
      if (here) desk.disconnect();
      if (paper) await new PaperApi(hub).delete(paper.id); else await hub.removeAccount(account.id);
    }
    await desk.reload();
    if (asking === "remove") go({ at: "list" });
    setAsking(null);
  });
  const use = useSubmit(async () => { if (!here) await desk.usePaper(account); desk.shut(); navigate("/chart"); });
  return (
    <>
      <div className="sheet-split"><span><strong>{here ? "✓ In use" : "Not in use"}</strong><span className="muted small">{paper ? "Pretend money at live prices" : `${account.login}, ${account.server}`}</span></span><Kind account={account} /></div>
      {paper ? (
        <dl className="sheet-facts">
          <dt>Status</dt><dd>{PAPER_STATUS[paper.status] ?? paper.status}</dd>
          <dt>Equity</dt><dd>{formatMoney(paper.equity, paper.currency)}</dd>
          <dt>Return</dt><dd>{pct(paper.profit_pct)}{paper.profit_target_pct > 0 ? ` of a ${pct(paper.profit_target_pct)} target` : ""}</dd>
          <dt>Lost today</dt><dd>{pct(paper.daily_dd_pct)}{paper.daily_dd_limit_pct > 0 ? ` of ${pct(paper.daily_dd_limit_pct)}` : ", no limit"}</dd>
          <dt>Below the start</dt><dd>{pct(paper.max_dd_pct)}{paper.max_dd_limit_pct > 0 ? ` of ${pct(paper.max_dd_limit_pct)}` : ", no limit"}</dd>
          <dt>Margin in use</dt><dd>{formatMoney(paper.margin_used, paper.currency)}</dd>
          <dt>Leverage</dt><dd>1 to {paper.leverage}</dd>
        </dl>
      ) : (
        <p className="muted small">{siteOf(brand).name} matches this number to its broker records to confirm you are its client. Signals start once it is confirmed.</p>
      )}
      <ErrorNote message={use.error} />
      {asking ? (
        <div className="sheet-ask" role="group" aria-label={asking === "reset" ? "Reset this account?" : "Remove this account?"}>
          <p>
            <strong>{asking === "reset" ? "Reset" : "Remove"} {accountLabel(account)}?</strong>{" "}
            {asking === "reset" ? "Its trades and history are cleared and it goes back to its starting balance. This can't be undone."
              : paper ? "Its trades and history go with it. This can't be undone."
              : "It comes off your list here and on your other devices. Nothing changes at your broker, and open trades stay open."}
          </p>
          <ErrorNote message={act.error} />
          <div className="sheet-actions">
            <button type="button" onClick={() => setAsking(null)}>Keep it as it is</button>
            <button type="button" className="danger" disabled={act.busy} onClick={() => act.submit()}>{asking === "reset" ? "Reset it" : "Remove it"}</button>
          </div>
        </div>
      ) : (
        <div className="sheet-actions is-wrap">
          {paper && <button type="button" className="primary" disabled={use.busy} onClick={() => use.submit()}>Trade on the chart</button>}
          {paper && <button type="button" onClick={() => go({ at: "paper", edit: account.id })}>Edit</button>}
          {paper && <button type="button" onClick={() => setAsking("reset")}>Reset…</button>}
          {!paper && (here
            ? <button type="button" onClick={() => { desk.disconnect(); go({ at: "list" }); }}>Log out</button>
            : <button type="button" className="primary" onClick={() => go({ at: "login", id: account.id })}>Log in</button>)}
          <button type="button" className="danger" onClick={() => setAsking("remove")}>Remove…</button>
        </div>
      )}
    </>
  );
}

/** Shown wherever the member is; the header's chip and every "Connect" open it. */
export function AccountsSheet() {
  const { desk, sheet, accounts } = useDesk();
  if (!sheet) return null;
  const go: Go = (view) => desk.open(view);
  const find = (id: number) => accounts?.find((a) => a.id === id);
  const about = sheet.at === "manage" || sheet.at === "login" ? find(sheet.id) : sheet.at === "paper" && sheet.edit !== undefined ? find(sheet.edit) : undefined;
  const missing = (sheet.at === "manage" || sheet.at === "login") && !about;
  const at = missing ? "list" : sheet.at;
  const back: AccountsView | null = at === "list" ? null
    : at === "mt5" || at === "other" || (at === "paper" && !about) ? { at: "add" }
    : at === "paper" && about ? { at: "manage", id: about.id } : { at: "list" };
  const title = at === "manage" && about ? accountLabel(about) : at === "paper" && about ? `Edit ${accountLabel(about)}` : TITLES[at];
  return (
    <Sheet title={title} onClose={() => desk.shut()} onBack={back ? () => go(back) : undefined}>
      {at === "list" && <List go={go} />}
      {at === "add" && <Add go={go} />}
      {at === "mt5" && <Mt5 />}
      {at === "other" && <Other go={go} />}
      {at === "paper" && <PaperForm key={about?.id ?? 0} edit={about?.paper} go={go} />}
      {at === "manage" && about && <Manage key={about.id} account={about} go={go} />}
      {at === "login" && about && <LogIn key={about.id} account={about} />}
      {at === "arm" && <Arm />}
    </Sheet>
  );
}

/** The account in use, on every page. */
export function AccountChip() {
  const { desk, account, link } = useDesk();
  const { state } = useDeskLive();
  const shown = account ?? (link.state === "connecting" || link.state === "lost" ? link.account : null);
  if (!shown) return <button type="button" className="account-chip" onClick={() => desk.open()}>○ Connect an account</button>;
  const armed = link.state === "on" && (shown.paper ? true : state?.engine.armed === true);
  const how = link.state === "connecting" ? "connecting" : link.state === "reconnecting" ? "reconnecting" : link.state === "lost" ? "not connected" : shown.paper ? "paper" : armed ? "armed" : "disarmed";
  const kind = accountKind(shown);
  return (
    <button type="button" className={`account-chip is-${kind === "Real money" ? "real" : kind.toLowerCase()}`} onClick={() => desk.open()}
      aria-label={`Account: ${accountLabel(shown)}, ${kind}, ${how}. Switch account`}>
      <span aria-hidden="true">{armed ? "●" : "○"}</span> <span className="account-chip-name">{shown.paper ? shown.paper.name : shown.login}</span>
      <span className="account-chip-kind">{link.state === "on" ? kind : how}</span> <span aria-hidden="true">▾</span>
    </button>
  );
}

/** Two things worth a line across the page: the broker cannot be reached, or trades are open with the desk disarmed. */
export function DeskStrip() {
  const { desk, account, link } = useDesk();
  const { state } = useDeskLive();
  if (link.state === "lost")
    return <button type="button" className="desk-strip is-alarm" onClick={() => desk.open(link.account.paper ? { at: "list" } : { at: "login", id: link.account.id })}><span aria-hidden="true">◆</span><span><strong>{accountLabel(link.account)} is not connected.</strong> {link.words}</span></button>;
  if (!account || account.paper) return null;
  if (link.state === "reconnecting" || (state && !state.engine.transport_up))
    return <button type="button" className="desk-strip is-alarm" onClick={() => desk.open()}><span aria-hidden="true">◆</span><span><strong>Broker link down.</strong> Orders can't reach MT5. Stops already at the broker still hold.</span></button>;
  if (automates(link) && state && !state.engine.armed && state.positions.length > 0 && !state.engine.find_only)
    return <button type="button" className="desk-strip" onClick={() => desk.open({ at: "arm" })}><span aria-hidden="true">▲</span><span><strong>Disarmed with trades open.</strong> The desk won't move stops for you.</span></button>;
  return null;
}
