// The member's data (download, delete, statistics) and signing out everywhere.

import { siteOf } from "../api/types";
import { useState } from "react";

import { dataFileName, DELETE_WORD, Privacy } from "../api/privacy";
import { useApp } from "../app/context";
import { Link, navigate } from "../app/router";
import { ErrorNote, Field, Notice, useLoad, useSubmit } from "../ui/ui";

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
    <section>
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
        Download a copy of everything {siteOf(brand).name} holds about you: your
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
        profile, and removes you from {siteOf(brand).name}'s Telegram groups. This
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

/** Ends this browser's sign-in, or every one. */
export function SignOut() {
  const { hub, brand } = useApp();
  const here = useSubmit(async () => {
    await hub.signOut();
    navigate("/sign-in", true);
  });
  const everywhere = useSubmit(async () => {
    await hub.signOutEverywhere();
    navigate("/sign-in", true);
  });
  const busy = here.busy || everywhere.busy;
  return (
    <section className="card" aria-labelledby="sign-out-title">
      <h2 id="sign-out-title">Sign out</h2>
      <p className="muted">Sign out of {siteOf(brand).name} in this browser, or on every phone and computer at once.</p>
      <div className="row-actions">
        <button type="button" onClick={() => here.submit()} disabled={busy}>{here.busy ? "Signing out…" : "Sign out here"}</button>
        <button type="button" className="danger" onClick={() => everywhere.submit()} disabled={busy}>{everywhere.busy ? "Signing out…" : "Sign out everywhere"}</button>
      </div>
      <ErrorNote message={here.error || everywhere.error} />
    </section>
  );
}
