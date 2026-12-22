// The member's account: who they are, and the MT5 account numbers they have
// linked. Only the number and server are ever sent; there is no password box.

import { useCallback, useState } from "react";

import { Problem } from "../api/http";
import { dataFileName, DELETE_WORD, Privacy } from "../api/privacy";
import type { Account } from "../api/types";
import { useApp } from "../app/context";
import { ArmedAccounts } from "../trading/ArmedAccounts";
import { Mt5ServerPicker, type PickedServer } from "../components/Mt5ServerPicker";
import { navigate } from "../app/router";
import { Link } from "../app/router";
import {
  ErrorNote,
  Field,
  Loading,
  Notice,
  Page,
  useLoad,
  useSubmit,
} from "../ui/ui";

const LOGIN = /^\d{1,15}$/;
// The hub's own rule: 1 to 127 characters, no control characters.
const SERVER = /^[^\u0000-\u001f\u007f]{1,127}$/;

/** A new account from the form, or a worded reason it cannot be added. */
export function parseNewAccount(
  login: string,
  server: string,
  mode: string,
): { login: number; server: string; mode: "real" | "demo" } {
  const l = login.trim();
  const s = server.trim();
  if (!LOGIN.test(l) || Number(l) <= 0)
    throw new Problem(
      "The account number is the digits MT5 shows as your login.",
    );
  if (!SERVER.test(s))
    throw new Problem(
      "Enter the server name exactly as MT5 shows it, for example VantageInternational-Live 3.",
    );
  return {
    login: Number(l),
    server: s,
    mode: mode === "demo" ? "demo" : "real",
  };
}

type BrokerProtocol = "MT5" | "FIX-4.4" | "cTrader";

function AddAccount({ onAdded }: { onAdded: () => void }) {
  const { hub } = useApp();
  const [protocol, setProtocol] = useState<BrokerProtocol>("MT5");
  const [login, setLogin] = useState("");
  const [server, setServer] = useState("");
  const [mode, setMode] = useState<"real" | "demo">("real");
  const [picked, setPicked] = useState<PickedServer | null>(null);
  const search = useCallback((q: string) => hub.searchMt5Servers(q), [hub]);
  const { busy, error, submit } = useSubmit(async () => {
    const parsed = parseNewAccount(login, protocol === "MT5" ? (picked?.name ?? "") : server, mode);
    await hub.addAccount({
      ...parsed,
      ...(protocol !== "MT5" ? { broker: protocol } : picked?.company ? { broker: picked.company } : {}),
    });
    setLogin("");
    setServer("");
    setPicked(null);
    onAdded();
  });
  const serverHint =
    protocol === "FIX-4.4"
      ? "FIX 4.4 / 5.0 SP2 endpoint & TargetCompID, e.g. fix-trade.broker.com:5201"
      : "cTrader Open API host, e.g. live.ctraderapi.com:5035 or demo.ctraderapi.com:5035";
  const loginLabel =
    protocol === "FIX-4.4"
      ? "Account / Sender ID (digits)"
      : protocol === "cTrader"
        ? "ctidTraderAccountId (digits)"
        : "Account number";
  return (
    <form
      className="form card"
      onSubmit={submit}
      noValidate
      aria-labelledby="add-title"
    >
      <h2 id="add-title" className="card-title">
        Link a broker account (MT5 · FIX API · cTrader)
      </h2>
      <fieldset className="choices">
        <legend>Broker protocol</legend>
        {(["MT5", "FIX-4.4", "cTrader"] as BrokerProtocol[]).map((p) => (
          <label key={p} className="choice">
            <input
              type="radio"
              name="protocol"
              checked={protocol === p}
              onChange={() => {
                setProtocol(p);
                if (p === "cTrader" && !server) {
                  setServer(mode === "demo" ? "demo.ctraderapi.com:5035" : "live.ctraderapi.com:5035");
                }
              }}
            />{" "}
            {p === "FIX-4.4" ? "FIX 4.4 / 5.0 API" : p === "cTrader" ? "cTrader Open API" : "MetaTrader 5"}
          </label>
        ))}
      </fieldset>
      <Field
        label={loginLabel}
        inputMode="numeric"
        autoComplete="off"
        required
        value={login}
        onValue={setLogin}
      />
      {protocol === "MT5" ? (
        <Mt5ServerPicker
          search={search}
          picked={picked}
          onPick={(s) => {
            setPicked(s);
            if (s) setMode(s.mode);
          }}
        />
      ) : (
        <Field
          label="Broker endpoint"
          autoComplete="off"
          required
          hint={serverHint}
          value={server}
          onValue={setServer}
        />
      )}
      <fieldset className="choices">
        <legend>Account type</legend>
        <label className="choice">
          <input
            type="radio"
            name="mode"
            checked={mode === "real"}
            onChange={() => setMode("real")}
          />{" "}
          Real money
        </label>
        <label className="choice">
          <input
            type="radio"
            name="mode"
            checked={mode === "demo"}
            onChange={() => setMode("demo")}
          />{" "}
          Demo
        </label>
      </fieldset>
      <p className="muted small">
        Zero-trust onboarding: passwords, FIX secrets, and cTrader OAuth tokens are never stored in
        the hub. Connect live execution directly on the trading page or native desktop app.
      </p>
      <ErrorNote message={error} />
      <button
        className="primary"
        type="submit"
        disabled={busy || !login || (protocol === "MT5" ? !picked : !server)}
      >
        {busy ? "Linking…" : `Link ${protocol} account`}
      </button>
    </form>
  );
}

function AccountRow({
  account,
  onRemoved,
}: {
  account: Account;
  onRemoved: () => void;
}) {
  const { hub } = useApp();
  const [confirming, setConfirming] = useState(false);
  const { busy, error, submit } = useSubmit(async () => {
    await hub.removeAccount(account.id);
    onRemoved();
  });
  return (
    <li className="card account">
      <div>
        <p className="account-login">
          {account.login}{" "}
          {account.broker && <span className="pill">{account.broker}</span>}{" "}
          <span className="muted">
            {account.mode === "demo" ? "Demo" : "Real money"}
          </span>
        </p>
        <p className="muted small">{account.server}</p>
      </div>
      <div className="account-actions">
        {confirming ? (
          <>
            <button
              type="button"
              className="danger"
              onClick={() => submit()}
              disabled={busy}
            >
              {busy ? "Removing…" : "Yes, remove it"}
            </button>
            <button
              type="button"
              onClick={() => setConfirming(false)}
              disabled={busy}
            >
              Keep it
            </button>
          </>
        ) : (
          <button
            type="button"
            onClick={() => setConfirming(true)}
            aria-label={`Remove account ${account.login}`}
          >
            Remove
          </button>
        )}
        <ErrorNote message={error} />
      </div>
    </li>
  );
}

/** Hand the browser a JSON file to save. */
function saveJson(value: unknown, name: string) {
  const blob = new Blob([JSON.stringify(value, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** UK GDPR: download everything we hold, or delete the account. */
export function YourData() {
  const { hub, brand } = useApp();
  const privacy = new Privacy(hub);
  const [saved, setSaved] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [password, setPassword] = useState("");
  const [word, setWord] = useState("");
  const [consentState, reloadConsent] = useLoad(() => privacy.statsConsent(), [hub]);
  const [consentNotice, setConsentNotice] = useState("");
  const toggleConsent = useSubmit(async () => {
    const current = consentState.state === "ready" ? consentState.value : true;
    const next = await privacy.setStatsConsent(!current);
    setConsentNotice(
      next
        ? "Enabled — your closed trades contribute anonymously (zero personal details)."
        : "Disabled — your trades are excluded from all anonymised platform statistics.",
    );
    reloadConsent();
  });
  const download = useSubmit(async () => {
    saveJson(await privacy.myData(), dataFileName(brand.id, new Date()));
    setSaved(true);
  });
  const erase = useSubmit(async () => {
    await privacy.deleteAccount(password, word);
    navigate("/sign-in", true);
  });
  return (
    <section aria-labelledby="your-data-title">
      <h2 id="your-data-title">Your data &amp; privacy</h2>
      <div className="card">
        <h3 className="card-title">Anonymised platform statistics</h3>
        <p className="muted small">
          Unless turned off, closed trade outcomes (symbol, lot size, currency, and net P&amp;L) are
          included in strictly anonymised, currency- and lot-normalised platform totals — never your
          name, email, or account number. See our <Link to="/terms">Terms &amp; Anonymised Statistics</Link>.
        </p>
        <div className="row-actions">
          <button
            type="button"
            className={consentState.state === "ready" && consentState.value ? "primary" : ""}
            disabled={toggleConsent.busy || consentState.state === "loading"}
            onClick={() => toggleConsent.submit()}
          >
            {toggleConsent.busy
              ? "Updating…"
              : consentState.state === "ready" && !consentState.value
                ? "Off — Turn on anonymised stats"
                : "On — Turn off anonymised stats"}
          </button>
        </div>
        {consentNotice && <Notice>{consentNotice}</Notice>}
        <ErrorNote message={toggleConsent.error} />
      </div>

      <p className="muted">
        Download a copy of everything {brand.name} holds about you: your
        account, linked MT5 account numbers, journal, event bookings, alerts and
        more. Passwords are never included. How long we
        keep each kind of data is in our data retention policy.
      </p>
      <button type="button" onClick={() => download.submit()} disabled={download.busy}>
        {download.busy ? "Preparing…" : "Download my data"}
      </button>
      {saved && <Notice>Your data was saved as a JSON file.</Notice>}
      <ErrorNote message={download.error} />

      <h3>Delete my account</h3>
      <p className="muted">
        Erases your sign-in, name, email and contacts, linked MT5 account
        numbers, journal, charts, scripts, event bookings, alerts and trader
        profile, and removes you from {brand.name}'s Telegram groups. This
        cannot be undone. Kept without your name, because the law requires
        it: a record that the account was erased (2 years), exchange
        data-usage records (24 months) and broker commission records
        (6 years). Backups drop your data within 30 days.
      </p>
      {deleting ? (
        <form className="form card" onSubmit={erase.submit} noValidate aria-label="Delete my account">
          <Field
            label="Your password"
            type="password"
            autoComplete="current-password"
            required
            value={password}
            onValue={setPassword}
          />
          <Field
            label={`Type ${DELETE_WORD} to confirm`}
            autoComplete="off"
            required
            value={word}
            onValue={setWord}
          />
          <ErrorNote message={erase.error} />
          <div className="row-actions">
            <button
              className="danger"
              type="submit"
              disabled={erase.busy || !password || word.trim() !== DELETE_WORD}
            >
              {erase.busy ? "Deleting…" : "Delete my account"}
            </button>
            <button type="button" onClick={() => setDeleting(false)} disabled={erase.busy}>
              Keep my account
            </button>
          </div>
        </form>
      ) : (
        <button type="button" className="danger" onClick={() => setDeleting(true)}>
          Delete my account…
        </button>
      )}
    </section>
  );
}

export function AccountPage() {
  const { hub, brand, user } = useApp();
  const [me, reload] = useLoad(() => hub.me(), [hub]);
  const [added, setAdded] = useState(false);
  const signOut = useSubmit(async () => {
    await hub.signOut();
    navigate("/sign-in", true);
  });
  const signOutAll = useSubmit(async () => {
    await hub.signOutEverywhere();
    navigate("/sign-in", true);
  });

  return (
    <Page title="Your account">
      <div className="row-actions">
        <Link to="/account/details" className="button">
          Your details
        </Link>
        <Link to="/account/security" className="button">
          Sign-in and security
        </Link>
        <Link to="/trade" className="button primary">
          Trading accounts
        </Link>
      </div>
      {user && (
        <p>
          Signed in as <strong>{user.name || user.email}</strong>
          {user.name && <span className="muted"> ({user.email})</span>}
        </p>
      )}

      <ArmedAccounts />

      <h2>MT5 accounts</h2>
      <p className="muted">
        {brand.name} matches these numbers to its broker records to confirm you
        are its client. Signals start once one is confirmed.
      </p>
      {me.state === "loading" && <Loading what="your accounts" />}
      {me.state === "failed" && <ErrorNote message={me.message} />}
      {me.state === "ready" &&
        (me.value.accounts.length === 0 ? (
          <p>No MT5 account linked yet. Add its number and server below, and signals start once it is confirmed.</p>
        ) : (
          <ul className="list">
            {me.value.accounts.map((a) => (
              <AccountRow key={a.id} account={a} onRemoved={reload} />
            ))}
          </ul>
        ))}
      {added && <Notice>Account linked.</Notice>}
      <AddAccount
        onAdded={() => {
          setAdded(true);
          reload();
        }}
      />

      <YourData />

      <h2>Sign out</h2>
      <p className="muted">
        Sign out of this browser across all {brand.name} subdomains, or revoke every active web and mobile session at once.
      </p>
      <div className="row-actions">
        <button
          type="button"
          onClick={() => signOut.submit()}
          disabled={signOut.busy || signOutAll.busy}
        >
          {signOut.busy ? "Signing out…" : "Sign out of this browser"}
        </button>
        <button
          type="button"
          className="danger"
          onClick={() => signOutAll.submit()}
          disabled={signOut.busy || signOutAll.busy}
        >
          {signOutAll.busy ? "Signing out everywhere…" : "Full sign out (all devices)"}
        </button>
      </div>
      <ErrorNote message={signOut.error || signOutAll.error} />
    </Page>
  );
}
