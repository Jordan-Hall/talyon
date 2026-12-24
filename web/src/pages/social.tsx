// Sign in with Google, Facebook or X: the buttons, and the accounts a member
// has connected. The hub offers them (`site.social`); none are shown without it.

import { useEffect, useMemo, useRef, useState } from "react";

import "./auth.css";
import type { SignInResult } from "../api/types";
import { siteOf } from "../api/types";
import { Security } from "../api/security";
import { useApp } from "../app/context";
import { ErrorNote, Field, Notice, useLoad, useSubmit } from "../ui/ui";

const NAMES: Record<string, string> = { google: "Google", facebook: "Facebook", x: "X" };
const nameOf = (id: string) => NAMES[id] ?? id;

/** Each provider's own mark, unaltered, as its brand rules ask. */
function Mark({ id }: { id: string }) {
  if (id === "google")
    return (
      <svg viewBox="0 0 48 48" aria-hidden="true">
        <path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z" />
        <path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z" />
        <path fill="#FBBC05" d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z" />
        <path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z" />
      </svg>
    );
  if (id === "facebook")
    return (
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path fill="#1877F2" d="M24 12.073c0-6.627-5.373-12-12-12s-12 5.373-12 12c0 5.99 4.388 10.954 10.125 11.854v-8.385H7.078v-3.47h3.047V9.43c0-3.007 1.792-4.669 4.533-4.669 1.312 0 2.686.235 2.686.235v2.953H15.83c-1.491 0-1.956.925-1.956 1.874v2.25h3.328l-.532 3.47h-2.796v8.385C19.612 23.027 24 18.062 24 12.073z" />
      </svg>
    );
  if (id === "x")
    return (
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path fill="#000" d="M18.901 1.153h3.68l-8.04 9.19L24 22.846h-7.406l-5.8-7.584-6.638 7.584H.474l8.6-9.83L0 1.154h7.594l5.243 6.932ZM17.61 20.644h2.039L6.486 3.24H4.298Z" />
      </svg>
    );
  return null;
}

/** How the trip to the provider ended, read once and taken out of the address. */
function useReturned(): string | null {
  const [how] = useState(() => new URLSearchParams(window.location.search).get("social"));
  useEffect(() => {
    if (how) window.history.replaceState(window.history.state, "", window.location.pathname);
  }, [how]);
  return how;
}

/** Off to the provider. Split out so a test can stand in for the browser. */
export const leave = { to: (url: string) => window.location.assign(url) };

/** Under the password form. `onResult` gets what a password would have given. */
export function SocialSignIn({ onResult }: { onResult: (r: SignInResult) => void }) {
  const { hub, brand } = useApp();
  const offered = siteOf(brand).social ?? [];
  const how = useReturned();
  const [going, setGoing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(
    how === "failed" ? "That sign-in didn’t go through. Try again, or use your password." : null,
  );
  const [finishing, setFinishing] = useState(how === "done");
  const asked = useRef(false);
  const failed = (e: unknown) => setError(e instanceof Error ? e.message : "That didn’t work. Try again.");

  useEffect(() => {
    // The answer works once, so it is asked for once.
    if (how !== "done" || asked.current) return;
    asked.current = true;
    hub
      .socialFinish()
      .then(onResult, failed)
      .finally(() => setFinishing(false));
  }, [how, hub, onResult]);

  if (!offered.length) return null;
  const go = (id: string) => {
    setError(null);
    setGoing(id);
    hub.socialStart(id).then(leave.to, (e: unknown) => {
      setGoing(null);
      failed(e);
    });
  };
  return (
    <div className="auth-social" role="group" aria-label="Other ways to sign in">
      <p className="auth-or">or</p>
      <ErrorNote message={error} />
      {finishing && <p role="status">Signing you in…</p>}
      {offered.map((id) => (
        <button key={id} type="button" className="auth-provider" disabled={going !== null || finishing} onClick={() => go(id)}>
          <Mark id={id} />
          {going === id ? `Opening ${nameOf(id)}…` : `Continue with ${nameOf(id)}`}
        </button>
      ))}
    </div>
  );
}

/** In Sign-in and security: connect one, see what is connected, take it off. */
export function ConnectedAccounts() {
  const { hub } = useApp();
  const api = useMemo(() => new Security(hub), [hub]);
  const [status, reload] = useLoad(() => api.social(), [api]);
  const how = useReturned();
  const [doing, setDoing] = useState<{ id: string; off: boolean } | null>(null);
  const [password, setPassword] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(how === "failed" ? "That didn’t go through, so nothing was connected. Try again." : null);
  const asked = useRef(false);

  useEffect(() => {
    if (how !== "done" || asked.current) return;
    asked.current = true;
    api
      .socialFinish()
      .then(
        ({ provider }) => setNotice(`${nameOf(provider)} is connected. You can sign in with it from now on.`),
        (e: unknown) => setError(e instanceof Error ? e.message : "That didn’t work. Try again."),
      )
      .finally(reload);
  }, [how, api, reload]);

  const action = useSubmit(async () => {
    if (!doing) return;
    if (!doing.off) {
      leave.to(await api.socialStart(doing.id, password));
      return;
    }
    await api.socialDisconnect(doing.id, password);
    choose(null);
    setNotice(`${nameOf(doing.id)} is disconnected.`);
    reload();
  });
  function choose(next: { id: string; off: boolean } | null) {
    setDoing(next);
    setPassword("");
    setNotice(null);
    setError(null);
    action.setError(null);
  }

  if (status.state !== "ready") return null;
  const { offered, connected } = status.value;
  const shown = [...offered, ...connected.map((c) => c.provider).filter((p) => !offered.includes(p))];
  if (!shown.length) return null;
  return (
    <section className="card" aria-labelledby="connected-accounts">
      <h2 id="connected-accounts">Connected accounts</h2>
      <p>Connect one to sign in without your password. We keep only its id and the name shown here. Resetting your password disconnects them all.</p>
      {notice && <Notice>{notice}</Notice>}
      <ErrorNote message={error} />
      {shown.map((id) => {
        const on = connected.find((c) => c.provider === id);
        return (
          <div key={id} className="auth-connected">
            <span className="auth-mark">
              <Mark id={id} />
            </span>
            <p>
              <strong>{nameOf(id)}</strong>
              <br />
              {on ? on.label || "Connected" : "Not connected"}
            </p>
            <button type="button" onClick={() => choose({ id, off: !!on })}>
              {on ? "Disconnect" : "Connect"} <span className="visually-hidden">{nameOf(id)}</span>
            </button>
          </div>
        );
      })}
      {doing && (
        <form className="form" onSubmit={action.submit}>
          <Field label={`Your password, to ${doing.off ? "disconnect" : "connect"} ${nameOf(doing.id)}`} type="password" autoComplete="current-password" required value={password} onValue={setPassword} />
          <ErrorNote message={action.error} />
          <button className="primary" disabled={action.busy}>
            {doing.off ? `Disconnect ${nameOf(doing.id)}` : `Continue to ${nameOf(doing.id)}`}
          </button>
          <button type="button" disabled={action.busy} onClick={() => choose(null)}>
            Cancel
          </button>
        </form>
      )}
    </section>
  );
}
